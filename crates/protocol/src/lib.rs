//! xtt-protocol — WebSocket wire messages, encoded with postcard (binary frames).
//!
//! Two channels share one socket:
//!  * **document ops** — durable, server-sequenced (`seq`), persisted, replayed on reconnect;
//!  * **presence** — ephemeral (cursor/selection/viewport), throttled, never persisted.
//!
//! OWNER: Eng 2. Changes here must be announced to Eng 1 (server) and QA.

use serde::{Deserialize, Serialize};
pub use xtt_doc::{ClientId, Element, ElementId, Op};

pub const PROTOCOL_VERSION: u16 = 1;
/// Server rejects frames larger than this.
pub const MAX_FRAME_BYTES: usize = 1 << 20;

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

pub fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, CodecError> {
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(CodecError::TooLarge(bytes.len()));
    }
    Ok(postcard::from_bytes(bytes)?)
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
}
