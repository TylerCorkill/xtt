//! xtt-protocol — WebSocket wire messages, encoded with postcard (binary frames).
//!
//! Two channels share one socket:
//!  * **document ops** — durable, server-sequenced (`seq`), persisted, replayed on reconnect;
//!  * **presence** — ephemeral (cursor/selection/viewport), throttled, never persisted.
//!
//! OWNER: Eng 2. Changes here must be announced to Eng 1 (server) and QA.

use serde::{Deserialize, Serialize};

pub mod frame;
pub use xtt_doc::{ClientId, Element, ElementId, Op};

pub const PROTOCOL_VERSION: u16 = 1;
/// Server rejects client frames larger than this.
pub const MAX_FRAME_BYTES: usize = 1 << 20;
/// Client accepts server frames up to this size (a `Welcome` snapshot of a big board
/// can exceed [`MAX_FRAME_BYTES`]).
pub const MAX_SERVER_FRAME_BYTES: usize = 64 << 20;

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
    Ops { batch_id: u64, ops: Vec<Op> },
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
    Ack { batch_id: u64, seq: u64 },
    /// Another client's batch, assigned `seq`.
    RemoteOps { from: ClientId, seq: u64, ops: Vec<Op> },
    PeerJoined(Peer),
    PeerLeft(ClientId),
    PeerPresence { client_id: ClientId, presence: Presence },
    PeerRenamed { client_id: ClientId, name: String },
    Error { code: ErrorCode, message: String },
    Pong(u64),
    /// Your batch `batch_id` was rejected (validation/size) and NOT applied; the
    /// connection stays open. The client drops it from its pending queue.
    /// (Appended last so earlier variant indices are unchanged.)
    Nack { batch_id: u64, code: ErrorCode, message: String },
}

#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("postcard: {0}")]
    Postcard(#[from] postcard::Error),
    #[error("frame too large: {0} bytes")]
    TooLarge(usize),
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

/// Client side: decode a server frame (limit [`MAX_SERVER_FRAME_BYTES`]).
pub fn decode_server_msg(bytes: &[u8]) -> Result<ServerMsg, CodecError> {
    decode_with_limit(bytes, MAX_SERVER_FRAME_BYTES)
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
            proptest::option::of((arb_f32(), arb_f32(), arb_f32(), arb_f32()).prop_map(|(x, y, w, h)| Rect { x, y, w, h })),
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
            (any::<u16>(), "[a-zA-Z0-9_-]{1,16}", any::<u64>(), ".{0,10}", proptest::option::of(any::<u64>())).prop_map(
                |(version, board_id, client_id, name, last_seq)| ClientMsg::Hello { version, board_id, client_id, name, last_seq }
            ),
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
        ]
    }

    fn arb_server_msg() -> impl Strategy<Value = ServerMsg> {
        prop_oneof![
            (any::<u64>(), any::<[u8; 4]>(), any::<u64>(), arb_sync(), proptest::collection::vec(arb_peer(), 0..3))
                .prop_map(|(client_id, color, seq, sync, peers)| ServerMsg::Welcome { client_id, color, seq, sync, peers }),
            (any::<u64>(), any::<u64>()).prop_map(|(batch_id, seq)| ServerMsg::Ack { batch_id, seq }),
            (any::<u64>(), any::<u64>(), arb_ops()).prop_map(|(from, seq, ops)| ServerMsg::RemoteOps { from, seq, ops }),
            arb_peer().prop_map(ServerMsg::PeerJoined),
            any::<u64>().prop_map(ServerMsg::PeerLeft),
            (any::<u64>(), arb_presence()).prop_map(|(client_id, presence)| ServerMsg::PeerPresence { client_id, presence }),
            (any::<u64>(), ".{0,10}").prop_map(|(client_id, name)| ServerMsg::PeerRenamed { client_id, name }),
            (arb_code(), ".{0,20}").prop_map(|(code, message)| ServerMsg::Error { code, message }),
            any::<u64>().prop_map(ServerMsg::Pong),
            (any::<u64>(), arb_code(), ".{0,20}").prop_map(|(batch_id, code, message)| ServerMsg::Nack { batch_id, code, message }),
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
            prop_assert_eq!(decode_server_msg(&bytes).unwrap(), m);
        }

        #[test]
        fn garbage_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
            let _ = decode::<ClientMsg>(&bytes);
            let _ = decode_server_msg(&bytes);
        }
    }

    #[test]
    fn too_large_rejected() {
        let big = vec![0u8; MAX_FRAME_BYTES + 1];
        assert!(matches!(decode::<ClientMsg>(&big), Err(CodecError::TooLarge(_))));
    }
}
