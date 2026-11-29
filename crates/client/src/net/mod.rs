//! WebSocket sync engine. OWNER: Eng 2.
//!
//! Contract used by app.rs:
//!   * `Net::connect(board_id, name)` opens the socket (and reconnects with backoff forever).
//!   * `send_ops(ops)` queues local ops (already applied optimistically to the Store);
//!     they are retained until Acked and re-sent after reconnect.
//!   * `set_presence(p)` is throttled internally (~30 Hz).
//!   * `poll()` drains inbound events once per frame.

use xtt_doc::{ClientId, Element, Op};
use xtt_protocol::{Peer, Presence};

#[derive(Clone, Debug)]
pub enum NetEvent {
    Connected { client_id: ClientId, color: [u8; 4], peers: Vec<Peer> },
    /// Replace local doc with this snapshot, then re-apply still-pending local ops.
    Snapshot(Vec<Element>),
    RemoteOps(Vec<Op>),
    PeerJoined(Peer),
    PeerLeft(ClientId),
    PeerPresence { client_id: ClientId, presence: Presence },
    PeerRenamed { client_id: ClientId, name: String },
    Disconnected,
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnState {
    Connecting,
    Online,
    Offline,
}

pub struct Net {
    pub client_id: ClientId,
    pub state: ConnState,
    // TODO(eng2): socket, pending queue, last_seq, backoff timer, presence throttle
}

impl Net {
    pub fn connect(_board_id: &str, _name: &str) -> Self {
        // TODO(eng2)
        Net { client_id: 1, state: ConnState::Offline }
    }
    pub fn send_ops(&mut self, _ops: Vec<Op>) {}
    pub fn set_presence(&mut self, _p: Presence) {}
    pub fn rename(&mut self, _name: &str) {}
    pub fn poll(&mut self) -> Vec<NetEvent> {
        Vec::new()
    }
    /// Count of local ops not yet acknowledged (shown as "saving…" in UI).
    pub fn pending(&self) -> usize {
        0
    }
}
