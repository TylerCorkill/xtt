//! xtt-protocol — WebSocket wire messages, encoded with postcard (binary frames).
//!
//! Two channels share one socket:
//!  * **document ops** — durable, server-sequenced (`seq`), persisted, replayed on reconnect;
//!  * **presence** — ephemeral (cursor/selection/viewport), throttled, never persisted.
//!
//! Server frames of at least [`COMPRESS_MIN_BYTES`] are sent lz4-compressed (wrapped in
//! [`ServerMsg::Compressed`]) when that saves enough; [`decode_server_msg`] unwraps them.
//!
//! Version history:
//!  * 1 — initial.
//!  * 2 — `Element` stamps are packed (see `xtt_doc` `stamps.rs`), presence is fanned out
//!    in [`ServerMsg::PeerPresenceBatch`] ticks, and large server frames are compressed.
//!  * 3 — board access control: [`ErrorCode::SignInRequired`] / [`ErrorCode::Forbidden`]
//!    before a close with 4401 / 4403. Identity comes from the session cookie, not Hello.
//!  * 4 — `Field::Arrowheads` / `Element::arrowheads` (heads at either end of an arrow):
//!    `Element` stamps pack 14 fields. Older clients are refused and reload.
//!
//! OWNER: Eng 2. Changes here must be announced to Eng 1 (server) and QA.

use serde::{Deserialize, Serialize};

pub mod frame;
pub use xtt_doc::{ClientId, Element, ElementId, Op};

pub const PROTOCOL_VERSION: u16 = 4;
/// Server rejects client frames larger than this.
pub const MAX_FRAME_BYTES: usize = 1 << 20;
/// Client accepts server frames up to this size (a `Welcome` snapshot of a big board
/// can exceed [`MAX_FRAME_BYTES`]). Applies to a compressed frame's contents too.
pub const MAX_SERVER_FRAME_BYTES: usize = 64 << 20;
/// Server frames smaller than this are never compressed.
pub const COMPRESS_MIN_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Presence {
    /// World-space cursor; None when the pointer left the canvas.
    pub cursor: Option<[f32; 2]>,
    pub selection: Vec<ElementId>,
    pub viewport: Option<Rect>,
    /// Currently active tool name, e.g. "rectangle" (for UI hints).
    pub tool: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Peer {
    pub client_id: ClientId,
    pub name: String,
    /// Assigned by the server from the designer's peer palette.
    pub color: [u8; 4],
    pub presence: Presence,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientMsg {
    /// Must be the first frame. `last_seq` = highest seq the client has applied
    /// (None on first load) so the server can send a delta instead of a snapshot.
    Hello {
        version: u16,
        board_id: String,
        client_id: ClientId,
        name: String,
        last_seq: Option<u64>,
    },
    /// A batch of local ops. `batch_id` is client-local and echoed in `Ack`.
    Ops {
        batch_id: u64,
        ops: Vec<Op>,
    },
    Presence(Presence),
    /// Update display name.
    Rename(String),
    Ping(u64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Sync {
    /// Full materialized state (includes tombstones) as of `Welcome.seq`.
    Snapshot(Vec<Element>),
    /// Op batches the client missed, in seq order: (seq, ops).
    Delta(Vec<(u64, Vec<Op>)>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ErrorCode {
    VersionMismatch,
    BadMessage,
    RateLimited,
    TooLarge,
    Internal,
    /// The board is private: sign in first (the socket then closes with 4401).
    SignInRequired,
    /// Signed in, but not a member of this private board (close 4403).
    Forbidden,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ServerMsg {
    Welcome {
        client_id: ClientId,
        color: [u8; 4],
        /// Board seq after applying `sync`.
        seq: u64,
        sync: Sync,
        peers: Vec<Peer>,
    },
    /// Your batch was accepted and assigned `seq` (it is NOT echoed back as RemoteOps).
    Ack {
        batch_id: u64,
        seq: u64,
    },
    /// Another client's batch, assigned `seq`.
    RemoteOps {
        from: ClientId,
        seq: u64,
        ops: Vec<Op>,
    },
    PeerJoined(Peer),
    PeerLeft(ClientId),
    /// Unused by protocol 2 servers, which send [`ServerMsg::PeerPresenceBatch`].
    PeerPresence {
        client_id: ClientId,
        presence: Presence,
    },
    PeerRenamed {
        client_id: ClientId,
        name: String,
    },
    Error {
        code: ErrorCode,
        message: String,
    },
    Pong(u64),
    /// Your batch `batch_id` was rejected (validation/size) and NOT applied; the
    /// connection stays open. The client drops it from its pending queue.
    /// (Appended last so earlier variant indices are unchanged.)
    Nack {
        batch_id: u64,
        code: ErrorCode,
        message: String,
    },
    /// The latest presence of every peer that changed during the last tick. One shared frame
    /// goes to every peer, so it can include the receiver's own entry: ignore it.
    PeerPresenceBatch(Vec<(ClientId, Presence)>),
    /// Another `ServerMsg`, postcard-encoded and lz4-compressed (block format, uncompressed
    /// size prepended). Produced by [`encode_server_msg`], unwrapped by [`decode_server_msg`];
    /// never nested.
    Compressed(Blob),
}

/// Bytes encoded as one length-prefixed run (not element by element).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob(pub Vec<u8>);

impl Serialize for Blob {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for Blob {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Blob;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("bytes")
            }
            fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> Result<Blob, E> {
                Ok(Blob(v.to_vec()))
            }
            fn visit_byte_buf<E: serde::de::Error>(self, v: Vec<u8>) -> Result<Blob, E> {
                Ok(Blob(v))
            }
        }
        d.deserialize_byte_buf(V)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("postcard: {0}")]
    Postcard(#[from] postcard::Error),
    #[error("frame too large: {0} bytes")]
    TooLarge(usize),
    #[error("bad compressed frame: {0}")]
    Compression(String),
}

pub fn encode<T: Serialize>(msg: &T) -> Result<Vec<u8>, CodecError> {
    Ok(postcard::to_allocvec(msg)?)
}

/// Decode with the client→server limit ([`MAX_FRAME_BYTES`]). Server side.
pub fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, CodecError> {
    decode_with_limit(bytes, MAX_FRAME_BYTES)
}

pub fn decode_with_limit<'a, T: Deserialize<'a>>(bytes: &'a [u8], limit: usize) -> Result<T, CodecError> {
    if bytes.len() > limit {
        return Err(CodecError::TooLarge(bytes.len()));
    }
    Ok(postcard::from_bytes(bytes)?)
}

/// Server side: encode a frame, compressing it when it is at least [`COMPRESS_MIN_BYTES`]
/// and lz4 shrinks it by at least an eighth.
pub fn encode_server_msg(msg: &ServerMsg) -> Result<Vec<u8>, CodecError> {
    Ok(compress_server_frame(encode(msg)?))
}

/// [`encode_server_msg`]'s compression step, for a frame already encoded (e.g. by
/// [`frame`]'s builders): returns it as is, or wrapped in [`ServerMsg::Compressed`].
pub fn compress_server_frame(raw: Vec<u8>) -> Vec<u8> {
    if raw.len() < COMPRESS_MIN_BYTES {
        return raw;
    }
    let packed = lz4_flex::compress_prepend_size(&raw);
    if packed.len() > raw.len() - raw.len() / 8 {
        return raw;
    }
    // Plain bytes: postcard serialization cannot fail.
    encode(&ServerMsg::Compressed(Blob(packed))).expect("encode Compressed")
}

/// Client side: decode a server frame (limit [`MAX_SERVER_FRAME_BYTES`], before and after
/// decompression). Never returns [`ServerMsg::Compressed`].
pub fn decode_server_msg(bytes: &[u8]) -> Result<ServerMsg, CodecError> {
    match decode_with_limit(bytes, MAX_SERVER_FRAME_BYTES)? {
        ServerMsg::Compressed(Blob(packed)) => {
            let bad = |e: &dyn std::fmt::Display| CodecError::Compression(e.to_string());
            let (size, _) = lz4_flex::block::uncompressed_size(&packed).map_err(|e| bad(&e))?;
            if size > MAX_SERVER_FRAME_BYTES {
                return Err(CodecError::TooLarge(size));
            }
            let raw = lz4_flex::decompress_size_prepended(&packed).map_err(|e| bad(&e))?;
            match decode_with_limit(&raw, MAX_SERVER_FRAME_BYTES)? {
                ServerMsg::Compressed(_) => Err(bad(&"nested")),
                m => Ok(m),
            }
        }
        m => Ok(m),
    }
}

/// Encoded size of a value (for splitting batches under the frame limit).
pub fn encoded_len<T: Serialize>(msg: &T) -> usize {
    postcard::experimental::serialized_size(msg).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let m = ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            board_id: "b".into(),
            client_id: 7,
            name: "Ada".into(),
            last_seq: Some(3),
        };
        let bytes = encode(&m).unwrap();
        assert_eq!(decode::<ClientMsg>(&bytes).unwrap(), m);
    }

    use proptest::prelude::*;
    use xtt_doc::testing::*;

    fn arb_presence() -> impl Strategy<Value = Presence> {
        (
            proptest::option::of((arb_f32(), arb_f32()).prop_map(|(x, y)| [x, y])),
            proptest::collection::vec(arb_element_id(), 0..4),
            proptest::option::of((arb_f32(), arb_f32(), arb_f32(), arb_f32()).prop_map(|(x, y, w, h)| Rect {
                x,
                y,
                w,
                h,
            })),
            proptest::option::of("[a-z]{0,10}"),
        )
            .prop_map(|(cursor, selection, viewport, tool)| Presence { cursor, selection, viewport, tool })
    }

    fn arb_peer() -> impl Strategy<Value = Peer> {
        (any::<u64>(), "[a-zA-Z ]{0,12}", any::<[u8; 4]>(), arb_presence())
            .prop_map(|(client_id, name, color, presence)| Peer { client_id, name, color, presence })
    }

    fn arb_ops() -> impl Strategy<Value = Vec<Op>> {
        proptest::collection::vec(arb_op(), 0..5)
    }

    fn arb_client_msg() -> impl Strategy<Value = ClientMsg> {
        prop_oneof![
            (any::<u16>(), "[a-zA-Z0-9_-]{1,16}", any::<u64>(), ".{0,10}", proptest::option::of(any::<u64>()))
                .prop_map(|(version, board_id, client_id, name, last_seq)| ClientMsg::Hello {
                    version,
                    board_id,
                    client_id,
                    name,
                    last_seq
                }),
            (any::<u64>(), arb_ops()).prop_map(|(batch_id, ops)| ClientMsg::Ops { batch_id, ops }),
            arb_presence().prop_map(ClientMsg::Presence),
            ".{0,10}".prop_map(ClientMsg::Rename),
            any::<u64>().prop_map(ClientMsg::Ping),
        ]
    }

    fn arb_sync() -> impl Strategy<Value = Sync> {
        prop_oneof![
            proptest::collection::vec(arb_element(), 0..4).prop_map(Sync::Snapshot),
            proptest::collection::vec((any::<u64>(), arb_ops()), 0..4).prop_map(Sync::Delta),
        ]
    }

    fn arb_code() -> impl Strategy<Value = ErrorCode> {
        prop_oneof![
            Just(ErrorCode::VersionMismatch),
            Just(ErrorCode::BadMessage),
            Just(ErrorCode::RateLimited),
            Just(ErrorCode::TooLarge),
            Just(ErrorCode::Internal),
            Just(ErrorCode::SignInRequired),
            Just(ErrorCode::Forbidden),
        ]
    }

    fn arb_server_msg() -> impl Strategy<Value = ServerMsg> {
        prop_oneof![
            (any::<u64>(), any::<[u8; 4]>(), any::<u64>(), arb_sync(), proptest::collection::vec(arb_peer(), 0..3))
                .prop_map(|(client_id, color, seq, sync, peers)| ServerMsg::Welcome {
                    client_id,
                    color,
                    seq,
                    sync,
                    peers
                }),
            (any::<u64>(), any::<u64>()).prop_map(|(batch_id, seq)| ServerMsg::Ack { batch_id, seq }),
            (any::<u64>(), any::<u64>(), arb_ops()).prop_map(|(from, seq, ops)| ServerMsg::RemoteOps {
                from,
                seq,
                ops
            }),
            arb_peer().prop_map(ServerMsg::PeerJoined),
            any::<u64>().prop_map(ServerMsg::PeerLeft),
            (any::<u64>(), arb_presence())
                .prop_map(|(client_id, presence)| ServerMsg::PeerPresence { client_id, presence }),
            (any::<u64>(), ".{0,10}").prop_map(|(client_id, name)| ServerMsg::PeerRenamed { client_id, name }),
            (arb_code(), ".{0,20}").prop_map(|(code, message)| ServerMsg::Error { code, message }),
            any::<u64>().prop_map(ServerMsg::Pong),
            (any::<u64>(), arb_code(), ".{0,20}").prop_map(|(batch_id, code, message)| ServerMsg::Nack {
                batch_id,
                code,
                message
            }),
            proptest::collection::vec((any::<u64>(), arb_presence()), 0..4).prop_map(ServerMsg::PeerPresenceBatch),
        ]
    }

    proptest! {
        #[test]
        fn client_msg_roundtrip(m in arb_client_msg()) {
            let bytes = encode(&m).unwrap();
            prop_assert_eq!(encoded_len(&m), bytes.len());
            prop_assert_eq!(decode::<ClientMsg>(&bytes).unwrap(), m);
        }

        #[test]
        fn server_msg_roundtrip(m in arb_server_msg()) {
            let bytes = encode(&m).unwrap();
            prop_assert_eq!(decode_server_msg(&bytes).unwrap(), m.clone());
            let bytes = encode_server_msg(&m).unwrap();
            prop_assert_eq!(decode_server_msg(&bytes).unwrap(), m);
        }

        #[test]
        fn garbage_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
            let _ = decode::<ClientMsg>(&bytes);
            let _ = decode_server_msg(&bytes);
        }
    }

    fn big_welcome() -> ServerMsg {
        let mut doc = xtt_doc::Document::new();
        for i in 0..200 {
            let op = xtt_doc::ops::create(
                &mut doc,
                7,
                xtt_doc::ElementKind::Text,
                vec![xtt_doc::Field::Text(format!("item {i}"))],
            );
            doc.apply(&op);
        }
        ServerMsg::Welcome { client_id: 1, color: [0; 4], seq: 9, sync: Sync::Snapshot(doc.snapshot()), peers: vec![] }
    }

    #[test]
    fn large_frames_compress() {
        let m = big_welcome();
        let raw = encode(&m).unwrap();
        let sent = encode_server_msg(&m).unwrap();
        assert!(sent.len() < raw.len() / 2, "{} vs {}", sent.len(), raw.len());
        assert!(matches!(decode::<ServerMsg>(&sent).unwrap(), ServerMsg::Compressed(_)));
        assert_eq!(decode_server_msg(&sent).unwrap(), m);
        // Small frames go out as is.
        let pong = ServerMsg::Pong(1);
        assert_eq!(encode_server_msg(&pong).unwrap(), encode(&pong).unwrap());
    }

    #[test]
    fn bad_compressed_frames_rejected() {
        let wrap = |b: Vec<u8>| encode(&ServerMsg::Compressed(Blob(b))).unwrap();
        // Garbage, a truncated block, and a declared size over the limit.
        assert!(decode_server_msg(&wrap(vec![1, 2, 3])).is_err());
        let mut packed = lz4_flex::compress_prepend_size(&encode(&big_welcome()).unwrap());
        packed.truncate(packed.len() / 2);
        assert!(decode_server_msg(&wrap(packed)).is_err());
        let mut huge = ((MAX_SERVER_FRAME_BYTES + 1) as u32).to_le_bytes().to_vec();
        huge.extend([0u8; 8]);
        assert!(matches!(decode_server_msg(&wrap(huge)), Err(CodecError::TooLarge(_))));
        // Never nested.
        let inner = encode(&ServerMsg::Compressed(Blob(vec![]))).unwrap();
        assert!(decode_server_msg(&wrap(lz4_flex::compress_prepend_size(&inner))).is_err());
    }

    #[test]
    fn too_large_rejected() {
        let big = vec![0u8; MAX_FRAME_BYTES + 1];
        assert!(matches!(decode::<ClientMsg>(&big), Err(CodecError::TooLarge(_))));
    }
}
