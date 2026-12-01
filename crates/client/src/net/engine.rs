//! Pure sync state machine (no I/O, time injected) so it is unit-testable natively.
//!
//! The socket wrapper feeds it `on_connecting / on_open / on_message / on_close`, calls
//! `tick(now)` once per frame (acting on the returned [`Action`]), then sends
//! `take_outgoing()` frames and hands `take_events()` to the app.

use std::collections::VecDeque;

use xtt_doc::{ClientId, Op};
use xtt_protocol::{
    ClientMsg, MAX_FRAME_BYTES, PROTOCOL_VERSION, Presence, ServerMsg, Sync, decode_server_msg, encode, frame,
};

use super::{ConnState, Denied, NetEvent};

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub ping_interval_ms: f64,
    /// No inbound frame for this long while online → treat the socket as dead.
    pub dead_after_ms: f64,
    /// Socket not open / not welcomed within this long → give up and retry.
    pub connect_timeout_ms: f64,
    /// Minimum gap between presence frames (~30 Hz).
    pub presence_interval_ms: f64,
    pub backoff_base_ms: f64,
    pub backoff_cap_ms: f64,
    pub max_batch_ops: usize,
    pub max_batch_bytes: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            ping_interval_ms: 15_000.0,
            dead_after_ms: 45_000.0,
            connect_timeout_ms: 10_000.0,
            presence_interval_ms: 33.0,
            backoff_base_ms: 300.0,
            backoff_cap_ms: 10_000.0,
            max_batch_ops: 500,
            max_batch_bytes: MAX_FRAME_BYTES * 3 / 4,
        }
    }
}

/// What the socket wrapper must do after `tick`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Open a new socket, then call `on_connecting(now)`.
    Connect,
    /// Close the current socket, then call `on_close(now)`.
    Close,
}

#[derive(Clone, Debug)]
struct Batch {
    id: u64,
    ops: Vec<Op>,
    /// The encoded `ClientMsg::Ops` frame, kept for resends after a reconnect.
    frame: Vec<u8>,
}

/// SplitMix64 — tiny deterministic PRNG for backoff jitter.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub struct SyncEngine {
    cfg: EngineConfig,
    board_id: String,
    name: String,
    client_id: ClientId,
    state: ConnState,
    /// Set once Welcome arrives on the current socket.
    welcomed: bool,
    last_seq: Option<u64>,
    /// Local ops queued this frame (coalesced into batches on `tick`).
    outbox: Vec<Op>,
    /// Batches not yet acked, in send order.
    pending: VecDeque<Batch>,
    next_batch_id: u64,
    events: Vec<NetEvent>,
    outgoing: Vec<Vec<u8>>,
    attempt: u32,
    reconnect_at: Option<f64>,
    connect_started: f64,
    last_recv: f64,
    last_ping: f64,
    presence: Option<Presence>,
    presence_sent: Option<Presence>,
    presence_at: f64,
    rng: Rng,
    /// Color assigned by the server in the last Welcome.
    pub color: Option<[u8; 4]>,
    /// Server said our protocol version is wrong, or refused access: never reconnect
    /// (the UI offers a reload, or shows the access gate).
    stopped: bool,
    /// Access to the board was refused (close 4401 / 4403).
    denied: Option<Denied>,
    /// A batch was Nacked: our optimistic state includes ops the server never applied.
    /// Reconnect without `last_seq` so the Welcome snapshot replaces local state.
    resync: bool,
}

/// Server close codes with special meaning (see docs/notes/eng1-backend.md).
pub const CLOSE_FELL_BEHIND: u16 = 1013;
pub const CLOSE_VERSION_MISMATCH: u16 = 4001;
/// Private board, not signed in.
pub const CLOSE_SIGN_IN_REQUIRED: u16 = 4401;
/// Private board, signed in but not a member.
pub const CLOSE_FORBIDDEN: u16 = 4403;

impl SyncEngine {
    pub fn new(board_id: &str, name: &str, client_id: ClientId, seed: u64) -> Self {
        Self::with_config(board_id, name, client_id, seed, EngineConfig::default())
    }

    pub fn with_config(board_id: &str, name: &str, client_id: ClientId, seed: u64, cfg: EngineConfig) -> Self {
        Self {
            cfg,
            board_id: board_id.to_string(),
            name: name.to_string(),
            client_id,
            state: ConnState::Offline,
            welcomed: false,
            last_seq: None,
            outbox: Vec::new(),
            pending: VecDeque::new(),
            next_batch_id: 1,
            events: Vec::new(),
            outgoing: Vec::new(),
            attempt: 0,
            reconnect_at: Some(f64::NEG_INFINITY),
            connect_started: 0.0,
            last_recv: 0.0,
            last_ping: 0.0,
            presence: None,
            presence_sent: None,
            presence_at: f64::NEG_INFINITY,
            rng: Rng::new(seed),
            color: None,
            stopped: false,
            denied: None,
            resync: false,
        }
    }

    pub fn state(&self) -> ConnState {
        self.state
    }
    pub fn client_id(&self) -> ClientId {
        self.client_id
    }
    pub fn board_id(&self) -> &str {
        &self.board_id
    }
    pub fn last_seq(&self) -> Option<u64> {
        self.last_seq
    }
    /// Local ops not yet acknowledged by the server (queued + in flight).
    pub fn pending_ops(&self) -> usize {
        self.outbox.len() + self.pending.iter().map(|b| b.ops.len()).sum::<usize>()
    }
    /// Un-acked batches (for diagnostics/tests).
    pub fn pending_batches(&self) -> usize {
        self.pending.len()
    }
    /// When the next reconnect attempt is due (ms, same clock as `now`).
    pub fn reconnect_at(&self) -> Option<f64> {
        self.reconnect_at
    }

    pub fn send_ops(&mut self, ops: Vec<Op>) {
        self.outbox.extend(ops);
    }

    pub fn set_presence(&mut self, p: Presence) {
        self.presence = Some(p);
    }

    pub fn rename(&mut self, name: &str) {
        self.name = name.to_string();
        if self.welcomed {
            self.push(&ClientMsg::Rename(self.name.clone()));
        }
    }

    // ---- socket lifecycle -------------------------------------------------------

    pub fn on_connecting(&mut self, now: f64) {
        self.state = ConnState::Connecting;
        self.welcomed = false;
        self.reconnect_at = None;
        self.connect_started = now;
        self.outgoing.clear();
    }

    pub fn on_open(&mut self, now: f64) {
        self.last_recv = now;
        self.last_ping = now;
        self.push(&ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            board_id: self.board_id.clone(),
            client_id: self.client_id,
            name: self.name.clone(),
            last_seq: self.last_seq,
        });
    }

    /// Close with the WebSocket close code (1013 → reconnect promptly; 4001, 4401, 4403 →
    /// stop).
    pub fn on_close_code(&mut self, now: f64, code: u16) {
        match code {
            CLOSE_SIGN_IN_REQUIRED | CLOSE_FORBIDDEN => {
                let d = if code == CLOSE_FORBIDDEN { Denied::Forbidden } else { Denied::SignInRequired };
                self.stopped = true;
                self.denied = Some(d);
                self.events.push(NetEvent::Denied(d));
                self.on_close(now);
            }
            CLOSE_VERSION_MISMATCH => {
                self.stopped = true;
                self.events.push(NetEvent::Error(
                    "VersionMismatch: the server runs a newer version, reload the page".into(),
                ));
                self.on_close(now);
            }
            CLOSE_FELL_BEHIND => {
                self.reconnect_at = Some(now + self.rng.next_f64() * 250.0);
                self.on_close(now);
            }
            _ => self.on_close(now),
        }
    }

    /// True once the server rejected our protocol version or refused access; no more
    /// reconnects.
    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Why the server refused us access to the board, if it did.
    pub fn denied(&self) -> Option<Denied> {
        self.denied
    }

    pub fn on_close(&mut self, now: f64) {
        if self.state == ConnState::Online {
            self.events.push(NetEvent::Disconnected);
        }
        self.state = ConnState::Offline;
        self.welcomed = false;
        self.outgoing.clear();
        if self.stopped {
            self.reconnect_at = None;
        } else if self.reconnect_at.is_none() {
            let exp = self.cfg.backoff_base_ms * 2f64.powi(self.attempt.min(20) as i32);
            let delay = exp.min(self.cfg.backoff_cap_ms);
            // "equal jitter": uniform in [delay/2, delay]
            let jittered = delay / 2.0 + self.rng.next_f64() * delay / 2.0;
            self.reconnect_at = Some(now + jittered);
            self.attempt = self.attempt.saturating_add(1);
        }
    }

    pub fn on_message(&mut self, bytes: &[u8], now: f64) {
        self.last_recv = now;
        let msg = match decode_server_msg(bytes) {
            Ok(m) => m,
            Err(e) => {
                self.events.push(NetEvent::Error(format!("bad frame: {e}")));
                return;
            }
        };
        match msg {
            ServerMsg::Welcome { client_id, color, seq, sync, peers } => {
                self.state = ConnState::Online;
                self.welcomed = true;
                self.attempt = 0;
                self.color = Some(color);
                self.events.push(NetEvent::Connected { client_id, color, peers });
                match sync {
                    Sync::Snapshot(els) => {
                        self.events.push(NetEvent::Snapshot(els));
                        let mine: Vec<Op> = self
                            .pending
                            .iter()
                            .flat_map(|b| b.ops.iter().cloned())
                            .chain(self.outbox.iter().cloned())
                            .collect();
                        if !mine.is_empty() {
                            self.events.push(NetEvent::RemoteOps(mine));
                        }
                    }
                    Sync::Delta(batches) => {
                        let ops: Vec<Op> = batches.into_iter().flat_map(|(_, ops)| ops).collect();
                        if !ops.is_empty() {
                            self.events.push(NetEvent::RemoteOps(ops));
                        }
                    }
                }
                self.last_seq = Some(seq);
                // Re-send everything un-acked, in order. The server applies idempotently.
                self.outgoing.extend(self.pending.iter().map(|b| b.frame.clone()));
                self.presence_sent = None;
                self.presence_at = f64::NEG_INFINITY;
            }
            ServerMsg::Ack { batch_id, seq } => {
                // Batches are processed in order per connection, so anything older than an
                // acked batch was either acked or rejected — drop it either way.
                while self.pending.front().is_some_and(|b| b.id <= batch_id) {
                    self.pending.pop_front();
                }
                self.bump_seq(seq);
            }
            ServerMsg::RemoteOps { seq, ops, .. } => {
                self.bump_seq(seq);
                self.events.push(NetEvent::RemoteOps(ops));
            }
            ServerMsg::PeerJoined(p) => self.events.push(NetEvent::PeerJoined(p)),
            ServerMsg::PeerLeft(id) => self.events.push(NetEvent::PeerLeft(id)),
            ServerMsg::PeerPresence { client_id, presence } => {
                self.events.push(NetEvent::PeerPresence { client_id, presence })
            }
            ServerMsg::PeerPresenceBatch(batch) => {
                // The shared batch may carry our own entry; the app ignores unknown peers,
                // but drop it here so it never counts as a change.
                let me = self.client_id;
                self.events.extend(
                    batch
                        .into_iter()
                        .filter(|(c, _)| *c != me)
                        .map(|(client_id, presence)| NetEvent::PeerPresence { client_id, presence }),
                );
            }
            // decode_server_msg unwraps these.
            ServerMsg::Compressed(_) => {}
            ServerMsg::PeerRenamed { client_id, name } => {
                self.events.push(NetEvent::PeerRenamed { client_id, name })
            }
            ServerMsg::Error { code, message } => {
                self.events.push(NetEvent::Error(format!("{code:?}: {message}")));
            }
            ServerMsg::Nack { batch_id, code, message } => {
                // Rejected and not applied by the server: stop resending it, and resync
                // from a fresh snapshot so our optimistic copy of it is rolled back.
                self.pending.retain(|b| b.id != batch_id);
                self.resync = true;
                self.events.push(NetEvent::Error(format!("batch {batch_id} rejected ({code:?}): {message}")));
            }
            ServerMsg::Pong(_) => {}
        }
    }

    fn bump_seq(&mut self, seq: u64) {
        self.last_seq = Some(self.last_seq.map_or(seq, |s| s.max(seq)));
    }

    fn push(&mut self, msg: &ClientMsg) {
        match encode(msg) {
            Ok(b) => self.outgoing.push(b),
            Err(e) => self.events.push(NetEvent::Error(format!("encode: {e}"))),
        }
    }

    /// Move queued ops into size-bounded batches (and send them if online). Each op is
    /// serialized exactly once; its bytes both size the batch and become part of the frame.
    fn flush_ops(&mut self) {
        if self.outbox.is_empty() {
            return;
        }
        let ops = std::mem::take(&mut self.outbox);
        let overhead = frame::CLIENT_OPS_HEADER_MAX;
        let mut cur: (Vec<Op>, Vec<Vec<u8>>) = Default::default();
        let mut cur_bytes = overhead;
        let mut batches: Vec<(Vec<Op>, Vec<Vec<u8>>)> = Vec::new();
        for op in ops {
            let bytes = frame::op(&op);
            let n = bytes.len();
            if n + overhead > self.cfg.max_batch_bytes {
                self.events.push(NetEvent::Error(format!("dropping op for {:?}: {n} bytes exceeds frame limit", op.id())));
                continue;
            }
            if !cur.0.is_empty() && (cur.0.len() >= self.cfg.max_batch_ops || cur_bytes + n > self.cfg.max_batch_bytes) {
                batches.push(std::mem::take(&mut cur));
                cur_bytes = overhead;
            }
            cur_bytes += n;
            cur.0.push(op);
            cur.1.push(bytes);
        }
        if !cur.0.is_empty() {
            batches.push(cur);
        }
        for (ops, parts) in batches {
            let id = self.next_batch_id;
            self.next_batch_id += 1;
            let frame = frame::client_ops(id, parts.iter().map(|p| p.as_slice()));
            if self.welcomed {
                self.outgoing.push(frame.clone());
            }
            self.pending.push_back(Batch { id, ops, frame });
        }
    }

    /// Per-frame housekeeping. Returns an action for the socket wrapper, if any.
    pub fn tick(&mut self, now: f64) -> Option<Action> {
        self.flush_ops();
        match self.state {
            ConnState::Offline => {
                if self.reconnect_at.is_some_and(|t| now >= t) {
                    return Some(Action::Connect);
                }
            }
            ConnState::Connecting => {
                if now - self.connect_started > self.cfg.connect_timeout_ms {
                    return Some(Action::Close);
                }
            }
            ConnState::Online => {
                if self.resync {
                    self.resync = false;
                    self.last_seq = None;
                    self.reconnect_at = Some(now);
                    return Some(Action::Close);
                }
                if now - self.last_recv > self.cfg.dead_after_ms {
                    return Some(Action::Close);
                }
                if now - self.last_ping >= self.cfg.ping_interval_ms {
                    self.last_ping = now;
                    self.push(&ClientMsg::Ping(now.max(0.0) as u64));
                }
                if let Some(p) = &self.presence
                    && self.presence_sent.as_ref() != Some(p)
                    && now - self.presence_at >= self.cfg.presence_interval_ms
                {
                    let p = p.clone();
                    self.presence_at = now;
                    self.presence_sent = Some(p.clone());
                    self.push(&ClientMsg::Presence(p));
                }
            }
        }
        None
    }

    /// Force a reconnect attempt as soon as possible (e.g. browser `online` event).
    pub fn reconnect_now(&mut self, now: f64) {
        if self.state == ConnState::Offline && !self.stopped {
            self.reconnect_at = Some(now);
        }
    }

    pub fn take_outgoing(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.outgoing)
    }

    pub fn take_events(&mut self) -> Vec<NetEvent> {
        std::mem::take(&mut self.events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::{Document, ElementKind, Field, ops};
    use xtt_protocol::{ErrorCode, decode};

    fn sent(e: &mut SyncEngine) -> Vec<ClientMsg> {
        e.take_outgoing().iter().map(|b| decode::<ClientMsg>(b).unwrap()).collect()
    }

    fn srv(e: &mut SyncEngine, m: ServerMsg, now: f64) {
        e.on_message(&encode(&m).unwrap(), now);
    }

    fn welcome(seq: u64, sync: Sync) -> ServerMsg {
        ServerMsg::Welcome { client_id: 7, color: [1, 2, 3, 255], seq, sync, peers: vec![] }
    }

    fn some_ops(n: usize) -> Vec<Op> {
        let mut d = Document::new();
        (0..n).map(|_| ops::create(&mut d, 7, ElementKind::Rectangle, vec![Field::Opacity(0.5)])).collect()
    }

    /// Connect + open + welcome.
    fn online(e: &mut SyncEngine, now: f64, sync: Sync, seq: u64) -> Vec<ClientMsg> {
        assert_eq!(e.tick(now), Some(Action::Connect));
        e.on_connecting(now);
        e.on_open(now);
        let hello = sent(e);
        srv(e, welcome(seq, sync), now);
        assert_eq!(e.state(), ConnState::Online);
        hello
    }

    #[test]
    fn handshake_and_ack() {
        let mut e = SyncEngine::new("b1", "Ada", 7, 1);
        let hello = online(&mut e, 0.0, Sync::Snapshot(vec![]), 0);
        assert!(matches!(&hello[..], [ClientMsg::Hello { last_seq: None, client_id: 7, .. }]));
        let ev = e.take_events();
        assert!(matches!(ev[0], NetEvent::Connected { client_id: 7, .. }));
        assert!(matches!(ev[1], NetEvent::Snapshot(_)));
        assert_eq!(ev.len(), 2);

        e.send_ops(some_ops(3));
        e.send_ops(some_ops(2));
        assert_eq!(e.pending_ops(), 5);
        e.tick(1.0);
        let out = sent(&mut e);
        assert_eq!(out.len(), 1, "coalesced into one batch per frame");
        let ClientMsg::Ops { batch_id, ops } = &out[0] else { panic!() };
        assert_eq!(ops.len(), 5);
        srv(&mut e, ServerMsg::Ack { batch_id: *batch_id, seq: 4 }, 2.0);
        assert_eq!(e.pending_ops(), 0);
        assert_eq!(e.last_seq(), Some(4));
    }

    #[test]
    fn presence_batches_and_compressed_frames() {
        let mut e = SyncEngine::new("b", "n", 7, 3);
        online(&mut e, 0.0, Sync::Snapshot(vec![]), 0);
        e.take_events();
        let at = |x: f32| Presence { cursor: Some([x, 0.0]), ..Default::default() };
        // Our own entry (7) is dropped; the rest become one event each.
        srv(&mut e, ServerMsg::PeerPresenceBatch(vec![(3, at(1.0)), (7, at(2.0)), (9, at(3.0))]), 1.0);
        let ev = e.take_events();
        assert_eq!(ev.len(), 2);
        assert!(matches!(&ev[0], NetEvent::PeerPresence { client_id: 3, presence } if presence.cursor == Some([1.0, 0.0])));
        assert!(matches!(&ev[1], NetEvent::PeerPresence { client_id: 9, .. }));

        // A large frame arrives compressed and is unwrapped before handling.
        let ops = some_ops(200);
        let frame = xtt_protocol::encode_server_msg(&ServerMsg::RemoteOps { from: 3, seq: 5, ops: ops.clone() }).unwrap();
        assert!(matches!(decode::<ServerMsg>(&frame).unwrap(), ServerMsg::Compressed(_)));
        e.on_message(&frame, 2.0);
        assert!(matches!(&e.take_events()[..], [NetEvent::RemoteOps(got)] if *got == ops));
        assert_eq!(e.last_seq(), Some(5));
    }

    #[test]
    fn offline_edits_resent_after_reconnect_with_delta() {
        let mut e = SyncEngine::new("b", "n", 7, 2);
        online(&mut e, 0.0, Sync::Snapshot(vec![]), 10);
        e.take_events();
        e.send_ops(some_ops(1));
        e.tick(1.0);
        let first = sent(&mut e);
        assert_eq!(first.len(), 1);
        e.on_close(2.0);
        assert_eq!(e.state(), ConnState::Offline);
        assert!(matches!(e.take_events()[..], [NetEvent::Disconnected]));
        // edit while offline
        e.send_ops(some_ops(2));
        e.tick(3.0);
        assert!(sent(&mut e).is_empty());
        assert_eq!(e.pending_batches(), 2);
        // reconnect after backoff
        let at = e.reconnect_at().unwrap();
        assert!(at > 2.0 && at <= 2.0 + 300.0);
        assert_eq!(e.tick(at - 0.5), None);
        assert_eq!(e.tick(at), Some(Action::Connect));
        e.on_connecting(at);
        e.on_open(at);
        let hello = sent(&mut e);
        assert!(matches!(&hello[..], [ClientMsg::Hello { last_seq: Some(10), .. }]));
        let remote = some_ops(1);
        srv(&mut e, welcome(12, Sync::Delta(vec![(11, remote.clone())])), at + 1.0);
        let ev = e.take_events();
        assert!(matches!(&ev[1], NetEvent::RemoteOps(o) if *o == remote));
        let resent = sent(&mut e);
        let ids: Vec<u64> = resent
            .iter()
            .filter_map(|m| if let ClientMsg::Ops { batch_id, .. } = m { Some(*batch_id) } else { None })
            .collect();
        assert_eq!(ids, vec![1, 2], "re-sent in order");
        // ack of the later batch drops both
        srv(&mut e, ServerMsg::Ack { batch_id: 2, seq: 14 }, at + 2.0);
        assert_eq!(e.pending_ops(), 0);
    }

    #[test]
    fn snapshot_reapplies_pending() {
        let mut e = SyncEngine::new("b", "n", 7, 3);
        let mine = some_ops(2);
        e.send_ops(mine.clone());
        e.tick(0.0); // flushes into pending while offline, returns Connect
        online(&mut e, 0.0, Sync::Snapshot(vec![]), 5);
        let ev = e.take_events();
        assert!(matches!(&ev[1], NetEvent::Snapshot(_)));
        assert!(matches!(&ev[2], NetEvent::RemoteOps(o) if *o == mine));
        assert!(sent(&mut e).iter().any(|m| matches!(m, ClientMsg::Ops { .. })));
    }

    #[test]
    fn backoff_grows_and_caps() {
        let mut e = SyncEngine::new("b", "n", 7, 4);
        let mut now = 0.0;
        let mut delays = vec![];
        for _ in 0..12 {
            assert_eq!(e.tick(now), Some(Action::Connect));
            e.on_connecting(now);
            e.on_close(now);
            let at = e.reconnect_at().unwrap();
            delays.push(at - now);
            now = at;
        }
        assert!(delays[0] <= 300.0 && delays[0] >= 150.0);
        assert!(delays[3] >= 1200.0);
        assert!(delays.iter().all(|d| *d <= 10_000.0));
        assert!(delays[11] >= 5_000.0);
        // a successful welcome resets the attempt counter
        assert_eq!(e.tick(now), Some(Action::Connect));
        e.on_connecting(now);
        e.on_open(now);
        srv(&mut e, welcome(0, Sync::Delta(vec![])), now);
        e.on_close(now);
        assert!(e.reconnect_at().unwrap() - now <= 300.0);
    }

    #[test]
    fn heartbeat_and_dead_socket() {
        let mut e = SyncEngine::new("b", "n", 7, 5);
        online(&mut e, 0.0, Sync::Snapshot(vec![]), 0);
        sent(&mut e);
        e.tick(14_000.0);
        assert!(sent(&mut e).is_empty());
        e.tick(15_000.0);
        assert!(matches!(sent(&mut e)[..], [ClientMsg::Ping(_)]));
        srv(&mut e, ServerMsg::Pong(1), 15_010.0);
        assert_eq!(e.tick(50_000.0), None);
        assert_eq!(e.tick(60_011.0), Some(Action::Close));
    }

    #[test]
    fn close_codes() {
        let mut e = SyncEngine::new("b", "n", 7, 10);
        online(&mut e, 0.0, Sync::Snapshot(vec![]), 0);
        e.on_close_code(100.0, CLOSE_FELL_BEHIND);
        assert!(e.reconnect_at().unwrap() <= 350.0);
        let at = e.reconnect_at().unwrap();
        assert_eq!(e.tick(at), Some(Action::Connect));
        e.on_connecting(at);
        e.on_close_code(at, CLOSE_VERSION_MISMATCH);
        assert!(e.is_stopped());
        assert_eq!(e.denied(), None);
        assert_eq!(e.tick(1e9), None);
        e.reconnect_now(1e9);
        assert_eq!(e.tick(1e9), None);
    }

    #[test]
    fn access_denied_is_terminal() {
        for (code, want) in [(CLOSE_SIGN_IN_REQUIRED, Denied::SignInRequired), (CLOSE_FORBIDDEN, Denied::Forbidden)] {
            let mut e = SyncEngine::new("b", "n", 7, 11);
            assert_eq!(e.tick(0.0), Some(Action::Connect));
            e.on_connecting(0.0);
            e.on_open(0.0);
            srv(
                &mut e,
                ServerMsg::Error { code: xtt_protocol::ErrorCode::Forbidden, message: "no".into() },
                1.0,
            );
            e.on_close_code(2.0, code);
            assert!(e.is_stopped());
            assert_eq!(e.denied(), Some(want));
            let evs = e.take_events();
            assert!(evs.iter().any(|ev| matches!(ev, NetEvent::Denied(d) if *d == want)), "{evs:?}");
            // Never online, so no Disconnected; and no reconnect loop.
            assert!(!evs.iter().any(|ev| matches!(ev, NetEvent::Disconnected)));
            assert_eq!(e.tick(1e9), None);
            e.reconnect_now(1e9);
            assert_eq!(e.tick(1e9), None);
        }
    }

    #[test]
    fn connect_timeout() {
        let mut e = SyncEngine::new("b", "n", 7, 6);
        assert_eq!(e.tick(0.0), Some(Action::Connect));
        e.on_connecting(0.0);
        assert_eq!(e.tick(5_000.0), None);
        assert_eq!(e.tick(10_001.0), Some(Action::Close));
    }

    #[test]
    fn presence_throttled_and_deduped() {
        let mut e = SyncEngine::new("b", "n", 7, 7);
        online(&mut e, 0.0, Sync::Snapshot(vec![]), 0);
        sent(&mut e);
        let p = |x: f32| Presence { cursor: Some([x, 0.0]), ..Default::default() };
        e.set_presence(p(1.0));
        e.tick(100.0);
        assert_eq!(sent(&mut e).len(), 1);
        e.set_presence(p(2.0));
        e.tick(110.0);
        assert!(sent(&mut e).is_empty(), "throttled");
        e.tick(133.0);
        assert!(matches!(&sent(&mut e)[..], [ClientMsg::Presence(q)] if *q == p(2.0)));
        e.tick(500.0);
        assert!(sent(&mut e).is_empty(), "unchanged presence not resent");
        // re-sent after reconnect
        e.on_close(600.0);
        let at = e.reconnect_at().unwrap();
        e.tick(at);
        e.on_connecting(at);
        e.on_open(at);
        sent(&mut e);
        srv(&mut e, welcome(0, Sync::Delta(vec![])), at);
        e.tick(at + 1.0);
        assert!(sent(&mut e).iter().any(|m| matches!(m, ClientMsg::Presence(_))));
    }

    #[test]
    fn large_batches_split() {
        let cfg = EngineConfig { max_batch_ops: 10, ..Default::default() };
        let mut e = SyncEngine::with_config("b", "n", 7, 8, cfg);
        online(&mut e, 0.0, Sync::Snapshot(vec![]), 0);
        sent(&mut e);
        e.send_ops(some_ops(25));
        e.tick(1.0);
        let out = sent(&mut e);
        assert_eq!(out.len(), 3);
        let cfg = EngineConfig { max_batch_bytes: 200, ..Default::default() };
        let mut e = SyncEngine::with_config("b", "n", 7, 8, cfg);
        online(&mut e, 0.0, Sync::Snapshot(vec![]), 0);
        sent(&mut e);
        e.send_ops(some_ops(20));
        e.tick(1.0);
        let out = sent(&mut e);
        assert!(out.len() > 1);
        assert!(out.iter().all(|m| encode(m).unwrap().len() <= 200));
    }

    #[test]
    fn errors_and_peers_surface() {
        let mut e = SyncEngine::new("b", "n", 7, 9);
        online(&mut e, 0.0, Sync::Snapshot(vec![]), 0);
        e.take_events();
        srv(&mut e, ServerMsg::Error { code: ErrorCode::RateLimited, message: "slow".into() }, 1.0);
        srv(&mut e, ServerMsg::PeerLeft(3), 1.0);
        e.on_message(&[0xff, 0xff, 0xff], 1.0);
        let ev = e.take_events();
        assert!(matches!(&ev[0], NetEvent::Error(m) if m.contains("RateLimited")));
        assert!(matches!(ev[1], NetEvent::PeerLeft(3)));
        assert!(matches!(ev[2], NetEvent::Error(_)));
        // Nack drops exactly that batch
        e.send_ops(some_ops(1));
        e.tick(2.0);
        e.send_ops(some_ops(1));
        e.tick(3.0);
        sent(&mut e);
        assert_eq!(e.pending_batches(), 2);
        srv(&mut e, ServerMsg::Nack { batch_id: 1, code: ErrorCode::BadMessage, message: "nope".into() }, 4.0);
        assert_eq!(e.pending_batches(), 1);
        assert!(matches!(&e.take_events()[..], [NetEvent::Error(m)] if m.contains("batch 1 rejected")));
        // ...and triggers an immediate full resync (snapshot, not delta)
        assert_eq!(e.tick(5.0), Some(Action::Close));
        e.on_close(5.0);
        assert_eq!(e.tick(5.0), Some(Action::Connect));
        e.on_connecting(5.0);
        e.on_open(5.0);
        assert!(matches!(&sent(&mut e)[..], [ClientMsg::Hello { last_seq: None, .. }]));
        srv(&mut e, welcome(9, Sync::Snapshot(vec![])), 6.0);
        let ev = e.take_events();
        assert!(matches!(&ev[..], [NetEvent::Disconnected, NetEvent::Connected { .. }, NetEvent::Snapshot(_), NetEvent::RemoteOps(o)] if o.len() == 1), "batch 2 re-applied over snapshot");
        sent(&mut e);
        e.rename("Bob");
        assert!(matches!(&sent(&mut e)[..], [ClientMsg::Rename(n)] if n == "Bob"));
    }
}
