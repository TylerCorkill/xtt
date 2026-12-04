//! WebSocket sync. OWNER: Eng 2.
//!
//! Contract used by app.rs:
//!   * `resolve_board_id()` → board id from `/b/{id}` (on `/` it generates one and
//!     `history.replaceState`s to `/b/{id}`). Call once at boot.
//!   * `Net::connect(board_id, name)` opens the socket (and reconnects with backoff forever).
//!   * `send_ops(ops)` queues local ops (already applied optimistically to the Store);
//!     ops queued in one frame are coalesced into one batch, retained until Acked and
//!     re-sent in order after reconnect.
//!   * `set_presence(p)` — call freely (e.g. every pointer move); sent at most ~30 Hz and
//!     only when changed.
//!   * `poll()` — call EVERY frame: drives the socket, flushes ops/presence/pings, and
//!     returns inbound events. Apply them in order: `Snapshot(els)` →
//!     `store.replace_with_snapshot(els)`; `RemoteOps(ops)` → `store.apply_all_owned(ops)`
//!     (also emitted right after a Snapshot carrying our still-pending local ops).
//!
//! The protocol logic lives in [`engine::SyncEngine`] (pure, native-testable); this file
//! is only the web-sys socket wrapper.

pub mod engine;
pub mod url;

#[cfg(target_arch = "wasm32")]
mod socket;

use xtt_doc::{ClientId, Element, Op};
use xtt_protocol::{Peer, Presence};

pub use engine::{Action, EngineConfig, SyncEngine};

#[derive(Clone, Debug)]
pub enum NetEvent {
    /// Fired on every successful (re)connect (after the server's Welcome).
    Connected {
        client_id: ClientId,
        color: [u8; 4],
        peers: Vec<Peer>,
    },
    /// Replace local doc with this snapshot. A `RemoteOps` with our still-pending local
    /// ops follows immediately, so just apply events in order.
    Snapshot(Vec<Element>),
    RemoteOps(Vec<Op>),
    PeerJoined(Peer),
    PeerLeft(ClientId),
    PeerPresence {
        client_id: ClientId,
        presence: Presence,
    },
    PeerRenamed {
        client_id: ClientId,
        name: String,
    },
    /// Lost an established connection (reconnect is automatic). Peers should be cleared.
    Disconnected,
    /// The server refused access to the board (close 4401 / 4403). Terminal: no reconnect.
    Denied(Denied),
    Error(String),
}

/// Why the server refused access to a private board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denied {
    /// Not signed in (close 4401).
    SignInRequired,
    /// Signed in, but not a member (close 4403).
    Forbidden,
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
    engine: SyncEngine,
    #[cfg(target_arch = "wasm32")]
    url: String,
    #[cfg(target_arch = "wasm32")]
    sock: Option<socket::Socket>,
}

impl Net {
    pub fn connect(board_id: &str, name: &str) -> Self {
        let client_id = platform::client_id();
        let engine = SyncEngine::new(board_id, name, client_id, platform::random_u64());
        let mut net = Net {
            client_id,
            state: engine.state(),
            #[cfg(target_arch = "wasm32")]
            url: platform::ws_url(board_id),
            #[cfg(target_arch = "wasm32")]
            sock: None,
            engine,
        };
        net.pump();
        net
    }

    pub fn send_ops(&mut self, ops: Vec<Op>) {
        if !ops.is_empty() {
            self.engine.send_ops(ops);
        }
    }

    pub fn set_presence(&mut self, p: Presence) {
        self.engine.set_presence(p);
    }

    pub fn rename(&mut self, name: &str) {
        self.engine.rename(name);
    }

    pub fn poll(&mut self) -> Vec<NetEvent> {
        self.pump();
        let ev = self.engine.take_events();
        self.state = self.engine.state();
        ev
    }

    /// Count of local ops not yet acknowledged (shown as "saving…" in UI).
    pub fn pending(&self) -> usize {
        self.engine.pending_ops()
    }

    /// Skip the backoff wait (e.g. on the browser `online` event or a "retry" click).
    pub fn reconnect_now(&mut self) {
        self.engine.reconnect_now(platform::now_ms());
    }

    /// Server rejected our protocol version (close 4001): show the reload notice.
    pub fn needs_reload(&self) -> bool {
        self.engine.is_stopped() && self.engine.denied().is_none()
    }

    /// Server refused access to the board (close 4401 / 4403): show the access gate.
    pub fn denied(&self) -> Option<Denied> {
        self.engine.denied()
    }

    #[cfg(target_arch = "wasm32")]
    fn pump(&mut self) {
        let now = platform::now_ms();
        if let Some(s) = &self.sock {
            let evs: Vec<socket::SockEvent> = s.inbox.borrow_mut().drain(..).collect();
            for ev in evs {
                match ev {
                    socket::SockEvent::Open => self.engine.on_open(now),
                    socket::SockEvent::Message(b) => self.engine.on_message(&b, now),
                    socket::SockEvent::Closed(code) => {
                        self.sock = None;
                        self.engine.on_close_code(now, code);
                        break;
                    }
                }
            }
        }
        match self.engine.tick(now) {
            Some(Action::Connect) => {
                self.engine.on_connecting(now);
                match socket::Socket::open(&self.url) {
                    Ok(s) => self.sock = Some(s),
                    Err(e) => {
                        web_sys::console::warn_2(&"xtt: websocket open failed".into(), &e);
                        self.engine.on_close(now);
                    }
                }
            }
            Some(Action::Close) => {
                self.sock = None;
                self.engine.on_close(now);
            }
            None => {}
        }
        let frames = self.engine.take_outgoing();
        if let Some(s) = &self.sock {
            for f in frames {
                if s.send(&f).is_err() {
                    self.sock = None;
                    self.engine.on_close(now);
                    break;
                }
            }
        }
    }

    /// Native builds have no socket: the engine runs (queues ops etc.) but never connects.
    #[cfg(not(target_arch = "wasm32"))]
    fn pump(&mut self) {
        let now = platform::now_ms();
        let _ = self.engine.tick(now);
        self.engine.take_outgoing();
    }
}

/// Board id for this page: `/b/{id}` → id; otherwise a fresh random id, and the URL is
/// rewritten to `/b/{id}` with `history.replaceState` (keeping query and hash).
#[cfg(target_arch = "wasm32")]
pub fn resolve_board_id() -> String {
    let Some(w) = web_sys::window() else { return url::random_board_id(platform::random_u64) };
    let loc = w.location();
    if let Some(id) = loc.pathname().ok().and_then(|p| url::board_id_from_path(&p)) {
        return id;
    }
    let id = url::random_board_id(platform::random_u64);
    let search = loc.search().unwrap_or_default();
    let hash = loc.hash().unwrap_or_default();
    if let Ok(h) = w.history() {
        let _ = h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&format!("/b/{id}{search}{hash}")));
    }
    id
}

#[cfg(target_arch = "wasm32")]
mod platform {
    use super::url;

    pub fn now_ms() -> f64 {
        web_sys::window().and_then(|w| w.performance()).map(|p| p.now()).unwrap_or_else(js_sys::Date::now)
    }

    pub fn random_u64() -> u64 {
        let hi = (js_sys::Math::random() * 4_294_967_296.0) as u64;
        let lo = (js_sys::Math::random() * 4_294_967_296.0) as u64;
        (hi << 32) | lo
    }

    /// Fresh random id per page load (never persisted). sessionStorage would be copied by
    /// "Duplicate tab", giving two live tabs one id: the server would kick one, and both
    /// could issue identical `(lamport, client)` stamps. A reload is simply a new peer;
    /// the doc's lamport clock (from the snapshot) keeps new stamps ahead of old ones.
    pub fn client_id() -> u64 {
        url::client_id_from_bits(random_u64())
    }

    pub fn ws_url(board_id: &str) -> String {
        let loc = web_sys::window().map(|w| w.location());
        let protocol = loc.as_ref().and_then(|l| l.protocol().ok()).unwrap_or_else(|| "http:".into());
        let host = loc.as_ref().and_then(|l| l.host().ok()).unwrap_or_else(|| "127.0.0.1:8080".into());
        url::ws_url(&protocol, &host, board_id)
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod platform {
    use std::sync::OnceLock;
    use std::time::Instant;

    pub fn now_ms() -> f64 {
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
    }

    pub fn random_u64() -> u64 {
        use std::hash::{BuildHasher, RandomState};
        RandomState::new().hash_one(now_ms().to_bits())
    }

    pub fn client_id() -> u64 {
        super::url::client_id_from_bits(random_u64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_net_queues_without_socket() {
        let mut n = Net::connect("b", "me");
        assert_ne!(n.client_id, 0);
        n.send_ops(vec![]);
        assert_eq!(n.pending(), 0);
        assert!(n.poll().is_empty());
        assert_eq!(n.state, ConnState::Offline);
    }

    /// Without a socket everything queues: ops stay pending, nothing is refused.
    #[test]
    fn native_net_forwards_to_the_engine() {
        let mut n = Net::connect("b", "me");
        let mut doc = xtt_doc::Document::default();
        let op = xtt_doc::ops::create(&mut doc, n.client_id, xtt_doc::ElementKind::Rectangle, vec![]);
        n.send_ops(vec![op]);
        assert_eq!(n.pending(), 1);
        n.set_presence(Presence { cursor: Some([1.0, 2.0]), ..Default::default() });
        n.rename("you");
        n.reconnect_now();
        n.poll();
        assert_eq!(n.pending(), 1);
        assert!(!n.needs_reload());
        assert_eq!(n.denied(), None);
    }
}
