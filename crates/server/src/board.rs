//! `BoardActor`: the single writer for one board. Owns the `Document`, the seq counter,
//! the in-memory op log used for `Sync::Delta`, and the set of connected peers.
//!
//! Ordering/durability: an accepted batch is applied and assigned `seq` immediately, then
//! queued for the store. Its `Ack` (to the sender) and `RemoteOps` (to everyone else) are
//! released only once the store reports the batch committed, so a seq that any client has
//! observed is never reused after a crash.
//!
//! Presence is coalesced: an update only replaces the peer's stored presence and marks it
//! dirty. At most once per `presence_tick` the actor encodes ONE `PeerPresenceBatch` with each
//! dirty peer's latest presence and sends that shared frame to every peer, instead of one
//! frame per update per receiver. An update arriving after a quiet tick goes out at once.

use crate::config::Config;
use crate::registry::Registry;
use crate::store::{Loaded, Store, WriteCmd};
use axum::body::Bytes;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use tracing::Instrument;
use xtt_doc::{Applied, ClientId, Document, Element, Op};
use xtt_protocol::{Peer, Presence, ServerMsg, Sync};

/// (color, ink) — designer peer palette (docs/DESIGN.md §9.1). Assigned in join order:
/// each joiner gets the lowest index not used by a connected peer (stable across a
/// client's reconnects while its slot is free). Only `color` goes on the wire.
/// Keep this the ONLY copy.
pub const PEER_PALETTE: [([u8; 4], [u8; 4]); 12] = [
    ([224, 49, 49, 255], [255, 255, 255, 255]),  // 0 Red
    ([11, 114, 133, 255], [255, 255, 255, 255]), // 1 Teal
    ([250, 176, 5, 255], [30, 30, 30, 255]),     // 2 Amber
    ([112, 72, 232, 255], [255, 255, 255, 255]), // 3 Violet
    ([130, 201, 30, 255], [30, 30, 30, 255]),    // 4 Lime
    ([214, 51, 108, 255], [255, 255, 255, 255]), // 5 Pink
    ([25, 113, 194, 255], [255, 255, 255, 255]), // 6 Blue
    ([253, 126, 20, 255], [30, 30, 30, 255]),    // 7 Orange
    ([43, 122, 57, 255], [255, 255, 255, 255]),  // 8 Green
    ([174, 62, 201, 255], [255, 255, 255, 255]), // 9 Magenta
    ([77, 171, 247, 255], [30, 30, 30, 255]),    // 10 Sky
    ([141, 90, 43, 255], [255, 255, 255, 255]),  // 11 Brown
];

/// Pre-encoded `ServerMsg` frame, cheap to clone for fan-out.
pub type Outbound = Bytes;
pub type PeerTx = mpsc::Sender<Outbound>;

pub const INBOX_CAPACITY: usize = 1024;

pub enum BoardCmd {
    Join {
        conn_id: u64,
        client_id: ClientId,
        name: String,
        last_seq: Option<u64>,
        tx: PeerTx,
        /// Fired once the Welcome is queued on `tx`. Dropped unanswered if the actor is
        /// shutting down — the caller should then retry via the registry.
        reply: oneshot::Sender<()>,
    },
    Leave {
        conn_id: u64,
    },
    Ops {
        conn_id: u64,
        batch_id: u64,
        ops: Vec<Op>,
    },
    Presence {
        conn_id: u64,
        presence: Presence,
    },
    Rename {
        conn_id: u64,
        name: String,
    },
    Export {
        reply: oneshot::Sender<ExportData>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

pub struct ExportData {
    pub seq: u64,
    /// Live elements in paint order.
    pub elements: Vec<Element>,
}

struct PeerState {
    client_id: ClientId,
    name: String,
    color: [u8; 4],
    presence: Presence,
    /// `presence` changed since the last batch went out.
    presence_dirty: bool,
    tx: PeerTx,
    /// Board seq at join; the Welcome already covered every batch ≤ this.
    joined_seq: u64,
}

impl PeerState {
    fn to_peer(&self) -> Peer {
        Peer {
            client_id: self.client_id,
            name: self.name.clone(),
            color: self.color,
            presence: self.presence.clone(),
        }
    }
}

/// Batch accepted but not yet durable.
struct Pending {
    seq: u64,
    from_conn: u64,
    batch_id: u64,
    /// Encoded RemoteOps for the other peers (None for an empty batch).
    remote: Option<Outbound>,
}

/// Board state rebuilt from disk.
pub struct Materialized {
    pub doc: Document,
    pub seq: u64,
    pub snapshot_seq: u64,
    pub log: VecDeque<(u64, Arc<Vec<Op>>)>,
    /// The log holds every batch in `(log_base, seq]`.
    pub log_base: u64,
    /// The snapshot was in an older storage format: write a current one.
    pub stale_snapshot: bool,
}

/// Latest snapshot + replay of later ops; keeps the contiguous tail of ops as the delta log.
pub fn materialize(loaded: Loaded, retain: u64) -> Materialized {
    let stale_snapshot = loaded.stale_snapshot;
    let (snapshot_seq, mut doc) = loaded.snapshot.unwrap_or_default();
    let mut seq = snapshot_seq;
    let mut log: VecDeque<(u64, Arc<Vec<Op>>)> = VecDeque::new();
    let mut log_base = snapshot_seq;
    for (s, ops) in loaded.ops {
        if s > snapshot_seq {
            for op in &ops {
                doc.apply(op);
            }
        }
        seq = seq.max(s);
        match log.back() {
            Some((last, _)) if s == last + 1 => {}
            _ => {
                if !log.is_empty() {
                    tracing::warn!(at = s, "gap in op log; delta window starts here");
                }
                log.clear();
                log_base = s.saturating_sub(1);
            }
        }
        log.push_back((s, Arc::new(ops)));
    }
    if log.back().is_none_or(|(last, _)| *last < seq) {
        log.clear();
        log_base = seq;
    }
    while log.len() as u64 > retain {
        if let Some((s, _)) = log.pop_front() {
            log_base = s;
        }
    }
    Materialized {
        doc,
        seq,
        snapshot_seq,
        log,
        log_base,
        stale_snapshot,
    }
}

pub struct BoardActor {
    id: Arc<str>,
    generation: u64,
    cfg: Arc<Config>,
    store: Store,
    registry: Registry,
    doc: Document,
    seq: u64,
    snapshot_seq: u64,
    log: VecDeque<(u64, Arc<Vec<Op>>)>,
    log_base: u64,
    peers: HashMap<u64, PeerState>,
    colors: HashMap<ClientId, usize>,
    pending: VecDeque<Pending>,
    durable_tx: Arc<watch::Sender<u64>>,
    durable_rx: watch::Receiver<u64>,
    durable_seq: u64,
    idle_since: Option<Instant>,
    /// When the pending presence batch goes out (Some while any peer is dirty).
    presence_due: Option<Instant>,
    /// When the last presence batch went out.
    presence_sent: Option<Instant>,
}

/// Spawn the actor task; returns its inbox. Loading happens inside the task, so commands
/// simply queue until the board is ready.
pub fn spawn(
    id: Arc<str>,
    generation: u64,
    cfg: Arc<Config>,
    store: Store,
    registry: Registry,
) -> mpsc::Sender<BoardCmd> {
    let (tx, rx) = mpsc::channel(INBOX_CAPACITY);
    let span = tracing::info_span!("board", board_id = %id);
    tokio::spawn(
        async move {
            let loaded = match store.load(&id).await {
                Ok(l) => l,
                Err(e) => {
                    tracing::error!(error = %e, "failed to load board");
                    registry.remove(&id, generation);
                    return; // dropping rx fails queued Joins → callers retry / give up
                }
            };
            let m = materialize(loaded, cfg.retain_ops);
            tracing::info!(seq = m.seq, elements = m.doc.len(), "board loaded");
            let (durable_tx, durable_rx) = watch::channel(m.seq);
            let stale_snapshot = m.stale_snapshot;
            let mut actor = BoardActor {
                id,
                generation,
                cfg,
                store,
                registry,
                doc: m.doc,
                seq: m.seq,
                snapshot_seq: m.snapshot_seq,
                log: m.log,
                log_base: m.log_base,
                peers: HashMap::new(),
                colors: HashMap::new(),
                pending: VecDeque::new(),
                durable_tx: Arc::new(durable_tx),
                durable_rx,
                durable_seq: m.seq,
                idle_since: Some(Instant::now()),
                presence_due: None,
                presence_sent: None,
            };
            if stale_snapshot {
                // Rewrite it in the current format (same seq), so the legacy decoder is
                // needed at most once per board.
                tracing::info!(seq = actor.snapshot_seq, "migrating snapshot to the current format");
                actor.snapshot();
            }
            actor.run(rx).await;
        }
        .instrument(span),
    );
    tx
}

fn encode(msg: &ServerMsg) -> Outbound {
    // ServerMsg contains only plain data; postcard serialization cannot fail.
    Bytes::from(xtt_protocol::encode_server_msg(msg).expect("encode ServerMsg"))
}

impl BoardActor {
    async fn run(mut self, mut rx: mpsc::Receiver<BoardCmd>) {
        let tick_every = (self.cfg.board_idle_evict / 4)
            .clamp(Duration::from_millis(50), Duration::from_secs(5));
        let mut tick = tokio::time::interval(tick_every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                cmd = rx.recv() => match cmd {
                    Some(BoardCmd::Shutdown { reply }) => {
                        self.close(&mut rx).await;
                        let _ = reply.send(());
                        return;
                    }
                    Some(cmd) => self.handle(cmd),
                    None => break,
                },
                Ok(()) = self.durable_rx.changed() => {
                    self.durable_seq = *self.durable_rx.borrow_and_update();
                    self.release();
                }
                _ = tokio::time::sleep_until(self.presence_due.unwrap_or_else(Instant::now)), if self.presence_due.is_some() => {
                    self.flush_presence();
                }
                _ = tick.tick() => {
                    if self.idle_since.is_some_and(|t| t.elapsed() >= self.cfg.board_idle_evict) {
                        tracing::info!(seq = self.seq, "evicting idle board");
                        self.close(&mut rx).await;
                        return;
                    }
                }
            }
        }
        self.close(&mut rx).await;
    }

    /// Snapshot if dirty, wait for the store, deregister, and drop anything still queued
    /// (queued Joins see their reply dropped and retry against a fresh actor).
    async fn close(&mut self, rx: &mut mpsc::Receiver<BoardCmd>) {
        if self.seq > self.snapshot_seq {
            self.snapshot();
        }
        self.store.flush().await;
        self.durable_seq = *self.durable_rx.borrow_and_update();
        self.release();
        self.registry.remove(&self.id, self.generation);
        rx.close();
        while let Ok(cmd) = rx.try_recv() {
            if let BoardCmd::Shutdown { reply } = cmd {
                let _ = reply.send(());
            }
        }
        self.peers.clear(); // closes every peer's outbound channel
    }

    fn handle(&mut self, cmd: BoardCmd) {
        match cmd {
            BoardCmd::Join {
                conn_id,
                client_id,
                name,
                last_seq,
                tx,
                reply,
            } => self.join(conn_id, client_id, name, last_seq, tx, reply),
            BoardCmd::Leave { conn_id } => self.drop_peers(vec![conn_id], "left"),
            BoardCmd::Ops {
                conn_id,
                batch_id,
                ops,
            } => self.ops(conn_id, batch_id, ops),
            BoardCmd::Presence { conn_id, presence } => {
                let Some(p) = self.peers.get_mut(&conn_id) else {
                    return;
                };
                p.presence = presence;
                p.presence_dirty = true;
                if self.presence_due.is_none() {
                    let now = Instant::now();
                    let next = self.presence_sent.map_or(now, |t| t + self.cfg.presence_tick);
                    self.presence_due = Some(next.max(now));
                }
            }
            BoardCmd::Rename { conn_id, name } => {
                let Some(p) = self.peers.get_mut(&conn_id) else {
                    return;
                };
                p.name = name.clone();
                let msg = encode(&ServerMsg::PeerRenamed {
                    client_id: p.client_id,
                    name,
                });
                self.broadcast(&msg, Some(conn_id));
            }
            BoardCmd::Export { reply } => {
                let elements = self.doc.visible_sorted().into_iter().cloned().collect();
                let _ = reply.send(ExportData {
                    seq: self.seq,
                    elements,
                });
            }
            BoardCmd::Shutdown { .. } => unreachable!("handled in run"),
        }
    }

    fn pick_color(&mut self, client_id: ClientId) -> [u8; 4] {
        let in_use: Vec<usize> = self
            .peers
            .values()
            .filter(|p| p.client_id != client_id)
            .filter_map(|p| self.colors.get(&p.client_id).copied())
            .collect();
        let idx = match self.colors.get(&client_id) {
            Some(&i) if !in_use.contains(&i) => i,
            _ => (0..PEER_PALETTE.len())
                .find(|i| !in_use.contains(i))
                .unwrap_or((client_id % PEER_PALETTE.len() as u64) as usize),
        };
        self.colors.insert(client_id, idx);
        PEER_PALETTE[idx].0
    }

    fn join(
        &mut self,
        conn_id: u64,
        client_id: ClientId,
        name: String,
        last_seq: Option<u64>,
        tx: PeerTx,
        reply: oneshot::Sender<()>,
    ) {
        // Same client id already connected (e.g. reconnect before the old socket timed
        // out): the new connection wins.
        let dups: Vec<u64> = self
            .peers
            .iter()
            .filter(|(_, p)| p.client_id == client_id)
            .map(|(c, _)| *c)
            .collect();
        if !dups.is_empty() {
            self.drop_peers(dups, "replaced by new connection");
        }
        let color = self.pick_color(client_id);
        let sync = match last_seq {
            Some(ls) if ls >= self.log_base && ls <= self.seq => {
                let from = self.log.partition_point(|(s, _)| *s <= ls);
                Sync::Delta(
                    self.log
                        .range(from..)
                        .map(|(s, ops)| (*s, (**ops).clone()))
                        .collect(),
                )
            }
            _ => Sync::Snapshot(self.doc.snapshot()),
        };
        let kind = if matches!(sync, Sync::Delta(_)) {
            "delta"
        } else {
            "snapshot"
        };
        let welcome = encode(&ServerMsg::Welcome {
            client_id,
            color,
            seq: self.seq,
            sync,
            peers: self.peers.values().map(PeerState::to_peer).collect(),
        });
        if tx.try_send(welcome).is_err() {
            return;
        }
        let _ = reply.send(());
        let peer = PeerState {
            client_id,
            name,
            color,
            presence: Presence::default(),
            presence_dirty: false,
            tx,
            joined_seq: self.seq,
        };
        tracing::info!(
            client_id,
            conn_id,
            ?last_seq,
            seq = self.seq,
            sync = kind,
            "peer joined"
        );
        let msg = encode(&ServerMsg::PeerJoined(peer.to_peer()));
        self.broadcast(&msg, None);
        self.peers.insert(conn_id, peer);
        self.idle_since = None;
    }

    fn ops(&mut self, conn_id: u64, batch_id: u64, ops: Vec<Op>) {
        let Some(peer) = self.peers.get(&conn_id) else {
            return;
        };
        let from = peer.client_id;
        if ops.is_empty() {
            self.pending.push_back(Pending {
                seq: self.seq,
                from_conn: conn_id,
                batch_id,
                remote: None,
            });
            self.release();
            return;
        }
        for op in &ops {
            if let Applied::UnknownElement(id) = self.doc.apply(op) {
                tracing::debug!(
                    client_id = from,
                    ?id,
                    "Set for unknown element (kept in log)"
                );
            }
        }
        self.seq += 1;
        let seq = self.seq;
        let bytes = postcard::to_allocvec(&ops).expect("encode ops");
        self.store.write(WriteCmd::Append {
            board: self.id.clone(),
            seq,
            bytes,
            durable: self.durable_tx.clone(),
        });
        let msg = ServerMsg::RemoteOps { from, seq, ops };
        let remote = encode(&msg);
        let ServerMsg::RemoteOps { ops, .. } = msg else {
            unreachable!()
        };
        tracing::debug!(
            client_id = from,
            seq,
            batch_id,
            n = ops.len(),
            "ops accepted"
        );
        self.log.push_back((seq, Arc::new(ops)));
        while self.log.len() as u64 > self.cfg.retain_ops {
            if let Some((s, _)) = self.log.pop_front() {
                self.log_base = s;
            }
        }
        if self.log.is_empty() {
            self.log_base = self.seq;
        }
        self.pending.push_back(Pending {
            seq,
            from_conn: conn_id,
            batch_id,
            remote: Some(remote),
        });
        if seq - self.snapshot_seq >= self.cfg.snapshot_every {
            self.snapshot();
        }
    }

    fn snapshot(&mut self) {
        // The whole Document (not just elements) so orphan Sets awaiting their Create survive.
        let bytes = postcard::to_allocvec(&self.doc).expect("encode snapshot");
        let prune_through = self.seq.checked_sub(self.cfg.retain_ops).filter(|p| *p > 0);
        tracing::info!(
            seq = self.seq,
            elements = self.doc.len(),
            bytes = bytes.len(),
            "snapshot"
        );
        self.store.write(WriteCmd::Snapshot {
            board: self.id.clone(),
            seq: self.seq,
            bytes,
            prune_through,
        });
        self.snapshot_seq = self.seq;
    }

    /// Deliver Acks/RemoteOps for every batch that is now durable.
    fn release(&mut self) {
        let mut dead = Vec::new();
        while self
            .pending
            .front()
            .is_some_and(|p| p.seq <= self.durable_seq)
        {
            let p = self.pending.pop_front().unwrap();
            if let Some(peer) = self.peers.get(&p.from_conn) {
                let ack = encode(&ServerMsg::Ack {
                    batch_id: p.batch_id,
                    seq: p.seq,
                });
                if peer.tx.try_send(ack).is_err() {
                    dead.push(p.from_conn);
                }
            }
            if let Some(remote) = &p.remote {
                for (cid, peer) in &self.peers {
                    if *cid != p.from_conn
                        && peer.joined_seq < p.seq
                        && peer.tx.try_send(remote.clone()).is_err()
                    {
                        dead.push(*cid);
                    }
                }
            }
        }
        if !dead.is_empty() {
            self.drop_peers(dead, "outbound queue full");
        }
    }

    /// Send one `PeerPresenceBatch` with every dirty peer's latest presence. A peer that was
    /// the only one to change doesn't get its own presence back; otherwise everyone gets the
    /// same frame.
    fn flush_presence(&mut self) {
        self.presence_due = None;
        self.presence_sent = Some(Instant::now());
        let mut changed = Vec::new();
        let mut only = None;
        for (conn, p) in self.peers.iter_mut().filter(|(_, p)| p.presence_dirty) {
            p.presence_dirty = false;
            changed.push((p.client_id, p.presence.clone()));
            only = Some(*conn);
        }
        if changed.is_empty() {
            return;
        }
        let except = if changed.len() == 1 { only } else { None };
        // Deterministic order (HashMap iteration isn't).
        changed.sort_by_key(|(c, _)| *c);
        let msg = encode(&ServerMsg::PeerPresenceBatch(changed));
        self.broadcast(&msg, except);
    }

    /// Send to all peers except `except`; peers with a full queue are dropped.
    fn broadcast(&mut self, msg: &Outbound, except: Option<u64>) {
        let dead: Vec<u64> = self
            .peers
            .iter()
            .filter(|(c, _)| Some(**c) != except)
            .filter(|(_, p)| p.tx.try_send(msg.clone()).is_err())
            .map(|(c, _)| *c)
            .collect();
        if !dead.is_empty() {
            self.drop_peers(dead, "outbound queue full");
        }
    }

    /// Remove peers (closing their outbound channel) and announce PeerLeft. Iterative,
    /// since announcing can itself overflow other peers' queues.
    fn drop_peers(&mut self, mut conns: Vec<u64>, reason: &str) {
        while let Some(conn) = conns.pop() {
            let Some(p) = self.peers.remove(&conn) else {
                continue;
            };
            tracing::info!(
                client_id = p.client_id,
                conn_id = conn,
                reason,
                "peer removed"
            );
            let still_here = self.peers.values().any(|o| o.client_id == p.client_id);
            if !still_here {
                let msg = encode(&ServerMsg::PeerLeft(p.client_id));
                for (c, other) in &self.peers {
                    if other.tx.try_send(msg.clone()).is_err() && !conns.contains(c) {
                        conns.push(*c);
                    }
                }
            }
        }
        if self.peers.is_empty() && self.idle_since.is_none() {
            self.idle_since = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xtt_doc::{ElementId, ElementKind, Stamp};

    fn create(l: u64) -> Op {
        Op::Create {
            id: ElementId::new(),
            kind: ElementKind::Rectangle,
            stamp: Stamp {
                lamport: l,
                client: 1,
            },
            fields: vec![],
        }
    }

    #[test]
    fn materialize_snapshot_plus_tail() {
        let pre = create(1);
        let snap = {
            let mut d = Document::new();
            d.apply(&pre);
            d
        };
        let loaded = Loaded {
            stale_snapshot: false,
            snapshot: Some((2, snap)),
            ops: vec![
                (1, vec![pre.clone()]),
                (2, vec![]),
                (3, vec![create(3)]),
                (4, vec![create(4)]),
            ],
        };
        let m = materialize(loaded, 10);
        assert_eq!(m.seq, 4);
        assert_eq!(m.doc.len(), 3);
        assert_eq!(m.log_base, 0);
        assert_eq!(m.log.len(), 4);

        let m = materialize(
            Loaded {
                stale_snapshot: false,
                snapshot: None,
                ops: vec![
                    (1, vec![create(1)]),
                    (2, vec![create(2)]),
                    (3, vec![create(3)]),
                ],
            },
            2,
        );
        assert_eq!((m.seq, m.log_base, m.log.len()), (3, 1, 2));
    }

    #[test]
    fn materialize_empty_and_pruned() {
        let m = materialize(Loaded::default(), 10);
        assert_eq!((m.seq, m.log_base), (0, 0));
        let m = materialize(
            Loaded {
                stale_snapshot: false,
                snapshot: Some((7, Document::new())),
                ops: vec![],
            },
            10,
        );
        assert_eq!((m.seq, m.log_base, m.log.len()), (7, 7, 0));
    }
}
