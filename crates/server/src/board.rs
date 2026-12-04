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
//!
//! Encode once: each batch's ops are serialized a single time. Those bytes are the store
//! row, the in-memory log entry and the body of the `RemoteOps` frame, and a `Sync::Delta`
//! reply is built by concatenating log entries (see `xtt_protocol::frame`).
//!
//! Access: the actor holds the board's [`Acl`] and decides every join with
//! [`acl::decide`]. A claim (a signed-in user joining an empty, unowned board nobody else
//! is on) sets the ACL at once and queues a `boards` row on the store; the claimer's
//! Welcome, and that of anyone allowed in meanwhile, waits until the row is committed.
//! Being the single writer, the actor decides a second joiner against the new ACL.
//! `AclChanged` (after an owner's HTTP change) reloads the ACL and revokes peers it no
//! longer allows; `Delete` closes everyone, deletes the board's rows and stops the actor.

use crate::acl::{self, Acl, Decision, Denied, UserId};
use crate::config::Config;
use crate::legacy::{SNAPSHOT_FORMAT, decode_snapshot};
use crate::registry::Registry;
use crate::store::{Loaded, Store};
use anyhow::Context;
use axum::body::Bytes;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::Instrument;
use xtt_doc::{Applied, ClientId, Document, Element, Op};
use xtt_protocol::{Peer, Presence, ServerMsg, frame};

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

pub const INBOX_CAPACITY: usize = 1024;

/// Sending half of a peer's outbound queue. The queue is bounded in frames and in bytes;
/// a send that would exceed either fails, and the actor then drops the peer. A frame into
/// an empty queue is always accepted, so one large Welcome fits.
pub struct PeerTx {
    tx: mpsc::Sender<Outbound>,
    queued: Arc<AtomicUsize>,
    max_bytes: usize,
    revoked: Arc<OnceLock<Denied>>,
}

/// Receiving half of a peer's outbound queue (owned by the connection's writer).
pub struct PeerRx {
    rx: mpsc::Receiver<Outbound>,
    queued: Arc<AtomicUsize>,
    revoked: Arc<OnceLock<Denied>>,
}

pub fn peer_channel(max_frames: usize, max_bytes: usize) -> (PeerTx, PeerRx) {
    let (tx, rx) = mpsc::channel(max_frames.max(1));
    let queued = Arc::new(AtomicUsize::new(0));
    let revoked = Arc::new(OnceLock::new());
    (
        PeerTx {
            tx,
            queued: queued.clone(),
            max_bytes,
            revoked: revoked.clone(),
        },
        PeerRx { rx, queued, revoked },
    )
}

impl PeerTx {
    /// Mark the peer's access as revoked, so that when the actor drops this sender the
    /// connection closes with `d`'s terminal code instead of "fell behind; reconnect".
    pub fn revoke(&self, d: Denied) {
        let _ = self.revoked.set(d);
    }

    /// Queue a frame; false if the queue is over budget or closed.
    pub fn try_send(&self, frame: Outbound) -> bool {
        let n = frame.len();
        let before = self.queued.fetch_add(n, Ordering::AcqRel);
        if (before > 0 && before + n > self.max_bytes) || self.tx.try_send(frame).is_err() {
            self.queued.fetch_sub(n, Ordering::AcqRel);
            return false;
        }
        true
    }
}

impl PeerRx {
    pub async fn recv(&mut self) -> Option<Outbound> {
        let f = self.rx.recv().await?;
        self.queued.fetch_sub(f.len(), Ordering::AcqRel);
        Some(f)
    }

    pub fn try_recv(&mut self) -> Option<Outbound> {
        let f = self.rx.try_recv().ok()?;
        self.queued.fetch_sub(f.len(), Ordering::AcqRel);
        Some(f)
    }

    /// Why the board closed this queue, if it revoked the peer's access.
    pub fn revoked(&self) -> Option<Denied> {
        self.revoked.get().copied()
    }
}

pub enum BoardCmd {
    Join {
        conn_id: u64,
        client_id: ClientId,
        name: String,
        last_seq: Option<u64>,
        /// The signed-in user, from the session cookie.
        user: Option<UserId>,
        tx: PeerTx,
        /// `Ok` once the Welcome is queued on `tx`; `Err` if access is refused. Dropped
        /// unanswered if the actor is shutting down — the caller should then retry via
        /// the registry.
        reply: oneshot::Sender<Result<(), Denied>>,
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
        user: Option<UserId>,
        reply: oneshot::Sender<Result<ExportData, Denied>>,
    },
    /// For the thumbnail endpoint: decide `user`'s read access like `Export`, then answer
    /// with the current seq, plus a copy of the document unless the caller's stored
    /// thumbnail is already at that seq (`have`).
    Thumbnail {
        user: Option<UserId>,
        have: Option<u64>,
        reply: oneshot::Sender<Result<ThumbnailSource, Denied>>,
    },
    /// The board's `boards`/`board_members` rows changed: reload the ACL and close
    /// connected peers who are no longer allowed (4401/4403). Sent by the management
    /// endpoints after their write commits.
    AclChanged,
    /// Delete the board: close every peer with 4403, flush, delete all its rows, and
    /// stop. The caller has checked ownership. `reply` gets whether the delete committed.
    Delete {
        reply: oneshot::Sender<bool>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

/// A `Join` being admitted (possibly after waiting for the board's claim to commit).
struct JoinReq {
    conn_id: u64,
    client_id: ClientId,
    name: String,
    last_seq: Option<u64>,
    user: Option<UserId>,
    tx: PeerTx,
    reply: oneshot::Sender<Result<(), Denied>>,
}

/// A claim being written. `joins` are admitted once it's durable.
struct PendingClaim {
    done: oneshot::Receiver<bool>,
    joins: Vec<JoinReq>,
}

/// Resolves when the pending claim's write finishes (never, with none pending).
async fn claim_done(claim: &mut Option<PendingClaim>) -> bool {
    match claim {
        Some(c) => (&mut c.done).await.unwrap_or(false),
        None => std::future::pending().await,
    }
}

/// What `BoardCmd::Thumbnail` answers.
pub enum ThumbnailSource {
    /// The stored thumbnail is current.
    Current,
    /// The document at `seq`, to draw (a cheap clone: elements are shared).
    Doc { seq: u64, doc: Document },
}

pub struct ExportData {
    pub seq: u64,
    /// Live elements in paint order.
    pub elements: Vec<Element>,
}

struct PeerState {
    client_id: ClientId,
    /// The signed-in user (re-checked whenever the ACL changes).
    user: Option<UserId>,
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

/// In-memory delta window: every batch in `(base, seq]`, as encoded `Vec<Op>` bytes.
#[derive(Default)]
pub struct OpLog {
    entries: VecDeque<(u64, Bytes)>,
    /// Sum of the entries' byte lengths.
    bytes: usize,
    base: u64,
}

impl OpLog {
    fn push(&mut self, seq: u64, ops: Bytes) {
        match self.entries.back() {
            Some((last, _)) if seq == last + 1 => {}
            _ => {
                if !self.entries.is_empty() {
                    tracing::warn!(at = seq, "gap in op log; delta window starts here");
                }
                self.entries.clear();
                self.bytes = 0;
                self.base = seq.saturating_sub(1);
            }
        }
        self.bytes += ops.len();
        self.entries.push_back((seq, ops));
    }

    /// Drop the oldest entries until within both budgets.
    fn trim(&mut self, max_batches: u64, max_bytes: usize) {
        while self.entries.len() as u64 > max_batches || self.bytes > max_bytes {
            let Some((s, b)) = self.entries.pop_front() else { break };
            self.bytes -= b.len();
            self.base = s;
        }
    }

    /// Empty log ending at `seq` (no delta possible from before it).
    fn reset(&mut self, seq: u64) {
        self.entries.clear();
        self.bytes = 0;
        self.base = seq;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn base(&self) -> u64 {
        self.base
    }

    /// Encoded `Sync::Delta` of every batch after `last_seq`, if the log covers it.
    fn delta_since(&self, last_seq: u64, seq: u64) -> Option<Vec<u8>> {
        if last_seq < self.base || last_seq > seq {
            return None;
        }
        let from = self.entries.partition_point(|(s, _)| *s <= last_seq);
        Some(frame::sync_delta(self.entries.range(from..).map(|(s, b)| (*s, &b[..]))))
    }
}

/// Board state rebuilt from disk.
pub struct Materialized {
    pub doc: Document,
    pub seq: u64,
    pub snapshot_seq: u64,
    /// Encoded size of the snapshot loaded (0 if none).
    pub snapshot_bytes: usize,
    /// Op bytes replayed on top of the snapshot.
    pub replayed_bytes: usize,
    pub log: OpLog,
    /// The snapshot was in an older storage format: write a current one.
    pub stale_snapshot: bool,
    /// None: unowned (public).
    pub acl: Option<Acl>,
}

/// Latest snapshot + replay of later ops; keeps the contiguous tail of ops as the delta
/// log (within `retain_batches` and `retain_bytes`). Only batches after the snapshot are
/// decoded. CPU-bound: run it off the async workers ([`load`]).
pub fn materialize(mut loaded: Loaded, retain_batches: u64, retain_bytes: usize) -> anyhow::Result<Materialized> {
    let acl = loaded.acl.take();
    let format = loaded.snapshot_format;
    let stale_snapshot = loaded.snapshot.is_some() && format != SNAPSHOT_FORMAT;
    let (snapshot_seq, snapshot_bytes, mut doc) = match &loaded.snapshot {
        Some((s, b)) => {
            let doc = decode_snapshot(format, b)
                .with_context(|| format!("decode snapshot seq {s} (format {format})"))?;
            (*s, b.len(), doc)
        }
        None => (0, 0, Document::new()),
    };
    let mut seq = snapshot_seq;
    let mut replayed_bytes = 0;
    let mut log = OpLog {
        base: snapshot_seq,
        ..Default::default()
    };
    for (s, bytes) in loaded.ops {
        if s > snapshot_seq {
            // Snapshots/op batches can exceed the wire frame limit: decode without it.
            let ops: Vec<Op> = postcard::from_bytes(&bytes).with_context(|| format!("decode ops seq {s}"))?;
            for op in ops {
                doc.apply_owned(op);
            }
            replayed_bytes += bytes.len();
        }
        seq = seq.max(s);
        log.push(s, bytes);
    }
    if log.entries.back().is_none_or(|(last, _)| *last < seq) {
        log.reset(seq);
    }
    log.trim(retain_batches, retain_bytes);
    Ok(Materialized {
        doc,
        seq,
        snapshot_seq,
        snapshot_bytes,
        replayed_bytes,
        log,
        stale_snapshot,
        acl,
    })
}

/// Read a board from the store and materialize it on a blocking thread.
pub async fn load(store: &Store, id: &str, retain_batches: u64, retain_bytes: usize) -> anyhow::Result<Materialized> {
    let loaded = store.load(id).await?;
    tokio::task::spawn_blocking(move || materialize(loaded, retain_batches, retain_bytes))
        .await
        .context("materialize task")?
}

pub struct BoardActor {
    id: Arc<str>,
    generation: u64,
    cfg: Arc<Config>,
    store: Store,
    registry: Registry,
    doc: Document,
    seq: u64,
    log: OpLog,
    /// Encoded `Sync::Snapshot` section as of `.0` (a seq); reused by every join until
    /// the next batch is applied.
    welcome_snapshot: Option<(u64, Bytes)>,
    snap: SnapshotState,
    peers: HashMap<u64, PeerState>,
    colors: HashMap<ClientId, usize>,
    /// None: unowned (public, unless `Config::allow_unowned_boards` is off).
    acl: Option<Acl>,
    /// A claim of this board whose `boards` row isn't committed yet.
    claim: Option<PendingClaim>,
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

/// Snapshot policy bookkeeping (see `Config::snapshot_*`).
struct SnapshotState {
    /// Seq covered by the last snapshot taken (possibly still being written).
    seq: u64,
    at: Instant,
    /// Encoded size of the last snapshot, filled in by the encoding task.
    last_bytes: Arc<AtomicUsize>,
    /// Op bytes logged since the last snapshot.
    logged_bytes: usize,
    /// Encoding/queueing of the last snapshot, off the actor.
    task: Option<JoinHandle<()>>,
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
            let m = match load(&store, &id, cfg.retain_ops, cfg.retain_bytes).await {
                Ok(m) => m,
                Err(e) => {
                    tracing::error!(error = %e, "failed to load board");
                    registry.remove(&id, generation);
                    return; // dropping rx fails queued Joins → callers retry / give up
                }
            };
            tracing::info!(seq = m.seq, elements = m.doc.len(), "board loaded");
            let (durable_tx, durable_rx) = watch::channel(m.seq);
            let stale_snapshot = m.stale_snapshot;
            let mut actor = BoardActor {
                id,
                generation,
                store,
                registry,
                doc: m.doc,
                seq: m.seq,
                log: m.log,
                welcome_snapshot: None,
                snap: SnapshotState {
                    seq: m.snapshot_seq,
                    // Eligible right away if the replay was already long.
                    at: Instant::now()
                        .checked_sub(cfg.snapshot_min_interval)
                        .unwrap_or_else(Instant::now),
                    last_bytes: Arc::new(AtomicUsize::new(m.snapshot_bytes)),
                    logged_bytes: m.replayed_bytes,
                    task: None,
                },
                cfg,
                peers: HashMap::new(),
                colors: HashMap::new(),
                acl: m.acl,
                claim: None,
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
                tracing::info!(seq = actor.snap.seq, "migrating snapshot to the current format");
                actor.snapshot();
            }
            actor.run(rx).await;
        }
        .instrument(span),
    );
    tx
}

pub(crate) fn encode(msg: &ServerMsg) -> Outbound {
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
                // The inbox never closes while the actor runs: the registry it holds keeps a
                // sender. The actor stops only by returning from one of these branches.
                Some(cmd) = rx.recv() => {
                    if self.handle(cmd, &mut rx).await {
                        return;
                    }
                }
                ok = claim_done(&mut self.claim) => {
                    if let Err(held) = self.claim_finished(ok) {
                        // The in-memory ACL can't be trusted: stop, so the next join
                        // reloads the board. The held joins are answered (dropped) only
                        // after the actor is deregistered, so their retries find a fresh one.
                        self.close(&mut rx).await;
                        drop(held);
                        return;
                    }
                }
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
                    self.maybe_snapshot();
                }
            }
        }
    }

    /// Snapshot if dirty, wait for the store, deregister, and drop anything still queued
    /// (queued Joins see their reply dropped and retry against a fresh actor).
    async fn close(&mut self, rx: &mut mpsc::Receiver<BoardCmd>) {
        if self.seq > self.snap.seq {
            self.snapshot();
        }
        if let Some(t) = self.snap.task.take() {
            let _ = t.await;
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

    /// Apply one command; true when the actor should stop (it has already closed).
    async fn handle(&mut self, cmd: BoardCmd, rx: &mut mpsc::Receiver<BoardCmd>) -> bool {
        match cmd {
            BoardCmd::Shutdown { reply } => {
                self.close(rx).await;
                let _ = reply.send(());
                return true;
            }
            BoardCmd::AclChanged => {
                if !self.reload_acl().await {
                    // Couldn't read the new ACL: stop rather than keep a stale one.
                    // Peers reconnect (1013) and join against a fresh load.
                    self.close(rx).await;
                    return true;
                }
            }
            BoardCmd::Delete { reply } => {
                let ok = self.delete(rx).await;
                let _ = reply.send(ok);
                return true;
            }
            BoardCmd::Join {
                conn_id,
                client_id,
                name,
                last_seq,
                user,
                tx,
                reply,
            } => {
                let j = JoinReq {
                    conn_id,
                    client_id,
                    name,
                    last_seq,
                    user,
                    tx,
                    reply,
                };
                self.join(j).await
            }
            BoardCmd::Leave { conn_id } => self.drop_peers(vec![conn_id], "left"),
            BoardCmd::Ops {
                conn_id,
                batch_id,
                ops,
            } => self.ops(conn_id, batch_id, ops).await,
            BoardCmd::Presence { conn_id, presence } => {
                let Some(p) = self.peers.get_mut(&conn_id) else {
                    return false;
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
                    return false;
                };
                p.name = name.clone();
                let msg = encode(&ServerMsg::PeerRenamed {
                    client_id: p.client_id,
                    name,
                });
                self.broadcast(&msg, Some(conn_id));
            }
            BoardCmd::Export { user, reply } => {
                let res = self.decide(user).as_read().map(|()| ExportData {
                    seq: self.seq,
                    elements: self.doc.visible_sorted().into_iter().cloned().collect(),
                });
                let _ = reply.send(res);
            }
            BoardCmd::Thumbnail { user, have, reply } => {
                let res = self.decide(user).as_read().map(|()| {
                    if have == Some(self.seq) {
                        ThumbnailSource::Current
                    } else {
                        ThumbnailSource::Doc {
                            seq: self.seq,
                            doc: self.doc.clone(),
                        }
                    }
                });
                let _ = reply.send(res);
            }
        }
        false
    }

    /// Re-read the ACL from the DB and close peers it no longer allows. False if the read
    /// failed.
    async fn reload_acl(&mut self) -> bool {
        if self.claim.is_some() {
            // Only an unowned board is claimed, and management needs an owner; the claim
            // in flight sets the ACL itself.
            tracing::warn!("ACL change while a claim is pending; ignored");
            return true;
        }
        match self.store.board_acl(&self.id).await {
            Ok(acl) => self.acl = acl,
            Err(e) => {
                tracing::error!(error = %e, "ACL reload failed");
                return false;
            }
        }
        let (acl, seq, allow_unowned) = (self.acl.clone(), self.seq, self.cfg.allow_unowned_boards);
        // Never `Claim` here: the board has peers.
        let revoked = self.revoke(|p| acl::decide(acl.as_ref(), p.user, seq, false, allow_unowned).as_read().err());
        tracing::info!(acl = ?self.acl, revoked, "ACL reloaded");
        true
    }

    /// Close the connections of the peers `deny` refuses, each with its denial's terminal
    /// code: an `Error` frame, then the close once their queue drains. Returns how many.
    fn revoke(&mut self, deny: impl Fn(&PeerState) -> Option<Denied>) -> usize {
        let mut ids = Vec::new();
        for (conn, p) in &self.peers {
            if let Some(d) = deny(p) {
                let _ = p.tx.try_send(encode(&ServerMsg::Error {
                    code: d.error_code(),
                    message: d.message().into(),
                }));
                p.tx.revoke(d);
                ids.push(*conn);
            }
        }
        let n = ids.len();
        self.drop_peers(ids, "access revoked");
        n
    }

    /// Delete the board (see [`BoardCmd::Delete`]). Every peer is closed with 4403, queued
    /// writes are flushed so none lands after the delete, then the rows go. The actor is
    /// deregistered only after the delete commits, so a join meanwhile waits in the inbox
    /// and (its reply dropped) retries against a fresh actor that loads an empty board.
    async fn delete(&mut self, rx: &mut mpsc::Receiver<BoardCmd>) -> bool {
        self.revoke(|_| Some(Denied::Forbidden));
        if let Some(c) = self.claim.take() {
            for j in c.joins {
                let _ = j.reply.send(Err(Denied::Forbidden));
            }
        }
        if let Some(t) = self.snap.task.take() {
            let _ = t.await;
        }
        self.store.flush().await;
        let ok = match self.store.delete_board(&self.id).await {
            Ok(()) => {
                tracing::info!(seq = self.seq, "board deleted");
                true
            }
            Err(e) => {
                tracing::error!(error = %e, "board delete failed");
                false
            }
        };
        self.registry.remove(&self.id, self.generation);
        rx.close();
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                BoardCmd::Shutdown { reply } => {
                    let _ = reply.send(());
                }
                // A second delete racing this one: the board is gone either way.
                BoardCmd::Delete { reply } => {
                    let _ = reply.send(ok);
                }
                _ => {}
            }
        }
        ok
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

    /// Encoded `Sync::Snapshot` of the current document, serialized from borrowed
    /// elements and cached until the document next changes.
    fn snapshot_section(&mut self) -> Bytes {
        if let Some((s, b)) = &self.welcome_snapshot
            && *s == self.seq
        {
            return b.clone();
        }
        let b = Bytes::from(frame::sync_snapshot(&self.doc.snapshot_refs()));
        self.welcome_snapshot = Some((self.seq, b.clone()));
        b
    }

    /// Access for `user` now. Joiners waiting on a claim count as peers.
    fn decide(&self, user: Option<UserId>) -> Decision {
        let peers_empty = self.peers.is_empty() && self.claim.is_none();
        acl::decide(
            self.acl.as_ref(),
            user,
            self.seq,
            peers_empty,
            self.cfg.allow_unowned_boards,
        )
    }

    async fn join(&mut self, j: JoinReq) {
        let user = j.user;
        let denied = match self.decide(user) {
            Decision::Allow => {
                match &mut self.claim {
                    Some(c) => c.joins.push(j),
                    None => self.admit(j),
                }
                return;
            }
            Decision::Claim => {
                let owner = user.expect("only a signed-in user claims");
                tracing::info!(owner, client_id = j.client_id, "claiming board");
                self.acl = Some(Acl::claimed(owner));
                let done = self
                    .store
                    .claim_board(self.id.clone(), owner, crate::accounts::session::now_secs())
                    .await;
                self.claim = Some(PendingClaim {
                    done,
                    joins: vec![j],
                });
                self.idle_since = None;
                return;
            }
            Decision::NeedSignIn => Denied::SignInRequired,
            Decision::Forbidden => Denied::Forbidden,
        };
        tracing::info!(client_id = j.client_id, ?user, ?denied, "join refused");
        let _ = j.reply.send(Err(denied));
    }

    /// The claim's write finished. On success, admit the joins that waited for it; on
    /// failure, forget the claim and hand back the waiting joins (the caller stops the actor).
    fn claim_finished(&mut self, ok: bool) -> Result<(), Vec<JoinReq>> {
        let c = self.claim.take().expect("claim_done resolves only with a claim pending");
        if !ok {
            tracing::error!("board claim was not recorded; reloading the board");
            self.acl = None;
            return Err(c.joins);
        }
        for j in c.joins {
            self.admit(j);
        }
        if self.peers.is_empty() && self.idle_since.is_none() {
            self.idle_since = Some(Instant::now());
        }
        Ok(())
    }

    fn admit(&mut self, j: JoinReq) {
        let JoinReq {
            conn_id,
            client_id,
            name,
            last_seq,
            user,
            tx,
            reply,
        } = j;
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
        let delta = last_seq.and_then(|ls| self.log.delta_since(ls, self.seq));
        let kind = if delta.is_some() { "delta" } else { "snapshot" };
        let sync = match delta {
            Some(d) => Bytes::from(d),
            None => self.snapshot_section(),
        };
        let peers: Vec<Peer> = self.peers.values().map(PeerState::to_peer).collect();
        let welcome = Bytes::from(xtt_protocol::compress_server_frame(frame::welcome(
            client_id, color, self.seq, &sync, &peers,
        )));
        if !tx.try_send(welcome) {
            return;
        }
        let _ = reply.send(Ok(()));
        let peer = PeerState {
            client_id,
            user,
            name,
            color,
            presence: Presence::default(),
            presence_dirty: false,
            tx,
            joined_seq: self.seq,
        };
        tracing::info!(client_id, conn_id, ?last_seq, seq = self.seq, sync = kind, bytes = sync.len(), "peer joined");
        let msg = encode(&ServerMsg::PeerJoined(peer.to_peer()));
        self.broadcast(&msg, None);
        self.peers.insert(conn_id, peer);
        self.idle_since = None;
    }

    async fn ops(&mut self, conn_id: u64, batch_id: u64, ops: Vec<Op>) {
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
        // The one serialization of this batch: store row, log entry and RemoteOps body.
        let body = Bytes::from(frame::ops(&ops));
        let n = ops.len();
        for op in ops {
            if let Applied::UnknownElement(id) = self.doc.apply_owned(op) {
                tracing::debug!(client_id = from, ?id, "Set for unknown element (kept in log)");
            }
        }
        self.seq += 1;
        let seq = self.seq;
        self.welcome_snapshot = None;
        // Waits only when the store's queue is over budget (backpressure).
        self.store
            .append(self.id.clone(), seq, body.clone(), self.durable_tx.clone())
            .await;
        let remote = Bytes::from(xtt_protocol::compress_server_frame(frame::remote_ops(from, seq, &body)));
        tracing::debug!(client_id = from, seq, batch_id, n, "ops accepted");
        self.snap.logged_bytes += body.len();
        self.log.push(seq, body);
        self.log.trim(self.cfg.retain_ops, self.cfg.retain_bytes);
        self.pending.push_back(Pending {
            seq,
            from_conn: conn_id,
            batch_id,
            remote: Some(remote),
        });
        self.maybe_snapshot();
    }

    /// Snapshot if the policy says one is due (see `Config::snapshot_*`).
    fn maybe_snapshot(&mut self) {
        if self.seq == self.snap.seq
            || self.snap.task.as_ref().is_some_and(|t| !t.is_finished())
            || self.snap.at.elapsed() < self.cfg.snapshot_min_interval
        {
            return;
        }
        let last = self.snap.last_bytes.load(Ordering::Relaxed);
        let bytes_due = self.snap.logged_bytes as f64
            >= (last as f64 * self.cfg.snapshot_log_ratio).max(self.cfg.snapshot_min_log_bytes as f64);
        let count_due = self.seq - self.snap.seq >= self.cfg.snapshot_every;
        if bytes_due || count_due {
            self.snapshot();
        }
    }

    /// Snapshot the current document. The actor only clones it (cheap: elements are
    /// shared `Arc`s); serialization and the store write happen on a blocking thread.
    fn snapshot(&mut self) {
        let prev = self.snap.task.take();
        // The whole Document (not just elements) so orphan Sets awaiting their Create survive.
        let doc = self.doc.clone();
        let seq = self.seq;
        let prune_through = seq.checked_sub(self.cfg.retain_ops).filter(|p| *p > 0);
        let store = self.store.clone();
        let board = self.id.clone();
        let size = self.snap.last_bytes.clone();
        // Owned boards keep a thumbnail (the boards page lists only those).
        let thumbnail = self.acl.is_some();
        let span = tracing::Span::current();
        self.snap.seq = seq;
        self.snap.at = Instant::now();
        self.snap.logged_bytes = 0;
        self.snap.task = Some(tokio::task::spawn_blocking(move || {
            let _g = span.enter();
            // Keep snapshots of one board in order.
            if let Some(prev) = prev {
                let _ = tokio::runtime::Handle::current().block_on(prev);
            }
            let bytes = postcard::to_allocvec(&doc).expect("encode snapshot");
            let thumbnail = thumbnail.then(|| crate::thumbnail::render(doc.visible_sorted()));
            drop(doc);
            tracing::info!(seq, elements_bytes = bytes.len(), "snapshot");
            size.store(bytes.len(), Ordering::Relaxed);
            store.snapshot_blocking(board, seq, bytes, prune_through, thumbnail);
        }));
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
                if !peer.tx.try_send(ack) {
                    dead.push(p.from_conn);
                }
            }
            if let Some(remote) = &p.remote {
                for (cid, peer) in &self.peers {
                    if *cid != p.from_conn
                        && peer.joined_seq < p.seq
                        && !peer.tx.try_send(remote.clone())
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
            .filter(|(_, p)| !p.tx.try_send(msg.clone()))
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
            tracing::info!(client_id = p.client_id, conn_id = conn, reason, "peer removed");
            // Client ids are unique among peers (`admit` drops a duplicate first).
            let msg = encode(&ServerMsg::PeerLeft(p.client_id));
            for (c, other) in &self.peers {
                if !other.tx.try_send(msg.clone()) && !conns.contains(c) {
                    conns.push(*c);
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

    fn enc(ops: Vec<Op>) -> Bytes {
        Bytes::from(frame::ops(&ops))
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
            snapshot_format: SNAPSHOT_FORMAT,
            snapshot: Some((2, Bytes::from(postcard::to_allocvec(&snap).unwrap()))),
            ops: vec![
                (1, enc(vec![pre.clone()])),
                // Covered by the snapshot: never decoded.
                (2, Bytes::from_static(b"\xff\xff not postcard")),
                (3, enc(vec![create(3)])),
                (4, enc(vec![create(4)])),
            ],
            acl: None,
        };
        let m = materialize(loaded, 10, usize::MAX).unwrap();
        assert_eq!(m.seq, 4);
        assert_eq!(m.doc.len(), 3);
        assert_eq!(m.log.base(), 0);
        assert_eq!(m.log.len(), 4);
        assert_eq!(m.replayed_bytes, m.log.entries.iter().skip(2).map(|(_, b)| b.len()).sum::<usize>());

        let m = materialize(
            Loaded {
                snapshot_format: SNAPSHOT_FORMAT,
                snapshot: None,
                ops: vec![
                    (1, enc(vec![create(1)])),
                    (2, enc(vec![create(2)])),
                    (3, enc(vec![create(3)])),
                ],
                acl: None,
            },
            2,
            usize::MAX,
        )
        .unwrap();
        assert_eq!((m.seq, m.log.base(), m.log.len()), (3, 1, 2));
    }

    #[test]
    fn materialize_trims_log_by_bytes() {
        let ops: Vec<(u64, Bytes)> = (1..=4).map(|s| (s, enc(vec![create(s)]))).collect();
        let one = ops[0].1.len();
        let m = materialize(Loaded { snapshot: None, ops, ..Default::default() }, 100, one * 2).unwrap();
        assert_eq!((m.seq, m.log.base(), m.log.len()), (4, 2, 2));
        assert_eq!(m.doc.len(), 4);
    }

    #[test]
    fn materialize_empty_and_pruned() {
        let m = materialize(Loaded::default(), 10, usize::MAX).unwrap();
        assert_eq!((m.seq, m.log.base()), (0, 0));
        let m = materialize(
            Loaded {
                snapshot_format: SNAPSHOT_FORMAT,
                snapshot: Some((7, Bytes::from(postcard::to_allocvec(&Document::new()).unwrap()))),
                ops: vec![],
                acl: None,
            },
            10,
            usize::MAX,
        )
        .unwrap();
        assert_eq!((m.seq, m.log.base(), m.log.len()), (7, 7, 0));
    }

    #[test]
    fn op_log_restarts_at_a_gap() {
        let mut log = OpLog::default();
        assert!(log.is_empty());
        for s in [1, 2, 5] {
            log.push(s, enc(vec![create(s)]));
        }
        // Batches 3 and 4 are missing: the window starts after them.
        assert_eq!((log.base(), log.len()), (4, 1));
        assert!(log.delta_since(2, 5).is_none());
        assert!(!log.is_empty());
    }

    #[test]
    fn materialize_rejects_an_unreadable_snapshot() {
        let loaded = Loaded {
            snapshot: Some((3, Bytes::from_static(&[0xff]))),
            snapshot_format: SNAPSHOT_FORMAT,
            ..Default::default()
        };
        let e = materialize(loaded, 10, usize::MAX).err().unwrap();
        assert!(format!("{e:#}").contains("decode snapshot seq 3"), "{e:#}");
    }

    /// A board stored in an older snapshot format is rewritten in the current one as soon
    /// as it loads.
    #[tokio::test]
    async fn old_snapshot_is_rewritten_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("t.db")).await.unwrap();
        let doc = crate::legacy::sample_doc();
        sqlx::query("INSERT INTO snapshots (board_id, seq, bytes, format) VALUES ('b', 5, ?, 1)")
            .bind(crate::legacy::encode_v1(&doc))
            .execute(store.pool())
            .await
            .unwrap();
        let registry = Registry::new(Arc::new(Config::default()), store.clone());
        registry.get_or_spawn("b").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while store.load("b").await.unwrap().snapshot_format != SNAPSHOT_FORMAT {
            assert!(Instant::now() < deadline, "snapshot not rewritten");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let loaded = store.load("b").await.unwrap();
        let (seq, bytes) = loaded.snapshot.unwrap();
        assert_eq!((seq, decode_snapshot(SNAPSHOT_FORMAT, &bytes).unwrap()), (5, doc));
        registry.shutdown_all().await;
        store.close().await;
    }

    #[test]
    fn delta_from_log_matches_encode() {
        let mut log = OpLog::default();
        let batches: Vec<(u64, Vec<Op>)> = (1..=3).map(|s| (s, vec![create(s)])).collect();
        for (s, o) in &batches {
            log.push(*s, enc(o.clone()));
        }
        let want = xtt_protocol::encode(&xtt_protocol::Sync::Delta(batches[1..].to_vec())).unwrap();
        assert_eq!(log.delta_since(1, 3).unwrap(), want);
        assert!(log.delta_since(4, 3).is_none());
        log.trim(1, usize::MAX);
        assert!(log.delta_since(1, 3).is_none());
        assert!(log.delta_since(2, 3).is_some());
    }

    #[test]
    fn peer_queue_budget_in_bytes() {
        let (tx, mut rx) = peer_channel(100, 10);
        // Empty queue: always accepted, even over budget.
        assert!(tx.try_send(Bytes::from(vec![0; 50])));
        assert!(!tx.try_send(Bytes::from(vec![0; 1])));
        assert_eq!(rx.try_recv().unwrap().len(), 50);
        assert!(tx.try_send(Bytes::from(vec![0; 6])));
        assert!(!tx.try_send(Bytes::from(vec![0; 5])));
        assert!(tx.try_send(Bytes::from(vec![0; 4])));
        let (tx, _rx) = peer_channel(1, 1 << 20);
        assert!(tx.try_send(Bytes::from_static(b"a")));
        assert!(!tx.try_send(Bytes::from_static(b"b")), "frame cap still applies");
    }
}
