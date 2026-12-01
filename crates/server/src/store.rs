//! SQLite persistence: an append-only op log plus periodic snapshots per board.
//!
//! Three background tasks, so board actors never await the disk except for backpressure:
//! * the **op writer** group-commits appends across boards. After each commit it bumps the
//!   board's `durable` watch, which is what lets the actor release Acks / RemoteOps. Its
//!   queue is bounded in commands and bytes, so a disk that falls behind pushes back on the
//!   actors (and through their inboxes, on clients) instead of buffering without limit;
//! * the **snapshot writer** writes snapshot blobs and prunes old ops in transactions of
//!   their own, so one board's large snapshot doesn't sit in every board's op commit;
//! * the **checkpointer** runs WAL checkpoints in the background (automatic checkpoints are
//!   off, since they would run inside whichever commit crossed the threshold).
//!
//! Rows hold postcard bytes exactly as they go on the wire (an encoded `Vec<Op>` per batch,
//! an encoded `Document` per snapshot); `load` returns them undecoded.

use anyhow::Context;
use axum::body::Bytes;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS ops (
        board_id TEXT NOT NULL,
        seq INTEGER NOT NULL,
        bytes BLOB NOT NULL,
        PRIMARY KEY (board_id, seq)
    )",
    "CREATE TABLE IF NOT EXISTS snapshots (
        board_id TEXT NOT NULL,
        seq INTEGER NOT NULL,
        bytes BLOB NOT NULL,
        PRIMARY KEY (board_id, seq)
    )",
    // Accounts (see `accounts/db.rs`). Times are unix seconds.
    "CREATE TABLE IF NOT EXISTS users (
        id INTEGER PRIMARY KEY,
        display_name TEXT NOT NULL,
        email TEXT NULL,
        created_at INTEGER NOT NULL
    )",
    "CREATE TABLE IF NOT EXISTS identities (
        provider TEXT NOT NULL,
        subject TEXT NOT NULL,
        user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        email TEXT NULL,
        PRIMARY KEY (provider, subject)
    )",
    "CREATE INDEX IF NOT EXISTS identities_user ON identities(user_id)",
    "CREATE TABLE IF NOT EXISTS sessions (
        token_hash BLOB PRIMARY KEY,
        user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        mfa_pending INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        expires_at INTEGER NOT NULL,
        last_seen INTEGER NOT NULL
    )",
    "CREATE INDEX IF NOT EXISTS sessions_user ON sessions(user_id)",
];

/// Queued op appends (commands) before `append` waits.
const OP_QUEUE: usize = 4096;
/// Queued op bytes before `append` waits.
const OP_QUEUE_BYTES: usize = 64 << 20;
/// Queued snapshots before `snapshot` waits.
const SNAP_QUEUE: usize = 16;
/// Most appends committed in one transaction.
const MAX_GROUP: usize = 512;
/// Background WAL checkpoint period.
const CHECKPOINT_EVERY: Duration = Duration::from_secs(1);

/// What a board looks like on disk, undecoded.
#[derive(Debug, Default)]
pub struct Loaded {
    /// Latest snapshot: (seq, encoded `Document` incl. tombstones).
    pub snapshot: Option<(u64, Bytes)>,
    /// Every retained op batch in ascending seq order, as an encoded `Vec<Op>` (may include
    /// batches ≤ snapshot seq, kept for delta sync).
    pub ops: Vec<(u64, Bytes)>,
}

enum OpCmd {
    Append {
        board: Arc<str>,
        seq: u64,
        bytes: Bytes,
        durable: Arc<watch::Sender<u64>>,
        /// Byte budget held until the row is committed.
        _permit: OwnedSemaphorePermit,
    },
    Flush(oneshot::Sender<()>),
}

enum SnapCmd {
    Write {
        board: Arc<str>,
        seq: u64,
        bytes: Vec<u8>,
        /// Delete ops with seq ≤ this (retention window).
        prune_through: Option<u64>,
    },
    Flush(oneshot::Sender<()>),
}

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
    ops_tx: mpsc::Sender<OpCmd>,
    op_bytes: Arc<Semaphore>,
    snap_tx: mpsc::Sender<SnapCmd>,
    tasks: Arc<tokio::sync::Mutex<Vec<JoinHandle<()>>>>,
}

impl Store {
    pub async fn open(path: &Path) -> anyhow::Result<Self> {
        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(5))
            .foreign_keys(true)
            // Checkpoints run on the background checkpointer, not inside op commits.
            .pragma("wal_autocheckpoint", "0");
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(opts)
            .await
            .with_context(|| format!("open sqlite db {}", path.display()))?;
        for stmt in SCHEMA {
            sqlx::query(*stmt)
                .execute(&pool)
                .await
                .context("create schema")?;
        }
        let (ops_tx, ops_rx) = mpsc::channel(OP_QUEUE);
        let (snap_tx, snap_rx) = mpsc::channel(SNAP_QUEUE);
        let tasks = vec![
            tokio::spawn(op_writer(pool.clone(), ops_rx)),
            tokio::spawn(snapshot_writer(pool.clone(), snap_rx)),
            tokio::spawn(checkpointer(pool.clone())),
        ];
        Ok(Self {
            pool,
            ops_tx,
            op_bytes: Arc::new(Semaphore::new(OP_QUEUE_BYTES)),
            snap_tx,
            tasks: Arc::new(tokio::sync::Mutex::new(tasks)),
        })
    }

    /// The connection pool, for queries that don't go through the writer tasks (accounts).
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Queue an op batch. Waits only while the writer is over its queue budget.
    pub async fn append(&self, board: Arc<str>, seq: u64, bytes: Bytes, durable: Arc<watch::Sender<u64>>) {
        let n = bytes.len().clamp(1, OP_QUEUE_BYTES) as u32;
        let Ok(permit) = self.op_bytes.clone().acquire_many_owned(n).await else {
            return;
        };
        let cmd = OpCmd::Append {
            board,
            seq,
            bytes,
            durable,
            _permit: permit,
        };
        if self.ops_tx.send(cmd).await.is_err() {
            tracing::error!("store writer gone; write dropped");
        }
    }

    /// Queue a snapshot from a blocking (non-async) thread.
    pub fn snapshot_blocking(&self, board: Arc<str>, seq: u64, bytes: Vec<u8>, prune_through: Option<u64>) {
        let cmd = SnapCmd::Write {
            board,
            seq,
            bytes,
            prune_through,
        };
        if self.snap_tx.blocking_send(cmd).is_err() {
            tracing::error!("snapshot writer gone; snapshot dropped");
        }
    }

    /// Wait until every write queued before this call is committed.
    pub async fn flush(&self) {
        let (tx, rx) = oneshot::channel();
        if self.ops_tx.send(OpCmd::Flush(tx)).await.is_ok() {
            let _ = rx.await;
        }
        let (tx, rx) = oneshot::channel();
        if self.snap_tx.send(SnapCmd::Flush(tx)).await.is_ok() {
            let _ = rx.await;
        }
    }

    /// Read a board's latest snapshot and retained ops, undecoded.
    pub async fn load(&self, board: &str) -> anyhow::Result<Loaded> {
        let snap = sqlx::query(
            "SELECT seq, bytes FROM snapshots WHERE board_id = ? ORDER BY seq DESC LIMIT 1",
        )
        .bind(board)
        .fetch_optional(&self.pool)
        .await?;
        let snapshot = match snap {
            Some(row) => {
                let seq: i64 = row.try_get("seq")?;
                let bytes: Vec<u8> = row.try_get("bytes")?;
                Some((seq as u64, Bytes::from(bytes)))
            }
            None => None,
        };
        let rows = sqlx::query("SELECT seq, bytes FROM ops WHERE board_id = ? ORDER BY seq")
            .bind(board)
            .fetch_all(&self.pool)
            .await?;
        let mut ops = Vec::with_capacity(rows.len());
        for row in rows {
            let seq: i64 = row.try_get("seq")?;
            let bytes: Vec<u8> = row.try_get("bytes")?;
            ops.push((seq as u64, Bytes::from(bytes)));
        }
        Ok(Loaded { snapshot, ops })
    }

    /// Flush and stop the background tasks, checkpoint, then close the pool.
    pub async fn close(&self) {
        self.flush().await;
        for h in self.tasks.lock().await.drain(..) {
            h.abort();
            let _ = h.await;
        }
        if let Err(e) = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.pool)
            .await
        {
            tracing::warn!(error = %e, "final WAL checkpoint failed");
        }
        self.pool.close().await;
    }
}

/// Run `f` up to three times (the DB may be briefly busy). Returns whether it succeeded.
async fn with_retry<'a, F, Fut>(what: &str, mut f: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: Future<Output = sqlx::Result<()>> + 'a,
{
    for attempt in 0..3 {
        match f().await {
            Ok(()) => return true,
            Err(e) if attempt < 2 => {
                tracing::warn!(error = %e, attempt, "{what} failed; retrying");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(e) => tracing::error!(error = %e, "{what} failed; dropping"),
        }
    }
    false
}

async fn op_writer(pool: SqlitePool, mut rx: mpsc::Receiver<OpCmd>) {
    let mut buf = Vec::with_capacity(MAX_GROUP);
    while rx.recv_many(&mut buf, MAX_GROUP).await > 0 {
        let mut flushes = Vec::new();
        let mut writes = Vec::new();
        for cmd in buf.drain(..) {
            match cmd {
                OpCmd::Flush(tx) => flushes.push(tx),
                OpCmd::Append {
                    board,
                    seq,
                    bytes,
                    durable,
                    _permit,
                } => writes.push((board, seq, bytes, durable, _permit)),
            }
        }
        if !writes.is_empty() {
            // On final failure, don't stall boards forever: the data in this group is lost.
            with_retry("sqlite op commit", || commit_ops(&pool, &writes)).await;
            let mut durable: HashMap<Arc<str>, (u64, Arc<watch::Sender<u64>>)> = HashMap::new();
            for (board, seq, _, d, _) in writes {
                let e = durable.entry(board).or_insert((seq, d));
                e.0 = e.0.max(seq);
            }
            for (_, (seq, d)) in durable {
                d.send_if_modified(|cur| {
                    if seq > *cur {
                        *cur = seq;
                        true
                    } else {
                        false
                    }
                });
            }
        }
        for f in flushes {
            let _ = f.send(());
        }
    }
}

type AppendRow = (Arc<str>, u64, Bytes, Arc<watch::Sender<u64>>, OwnedSemaphorePermit);

async fn commit_ops(pool: &SqlitePool, writes: &[AppendRow]) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for (board, seq, bytes, _, _) in writes {
        sqlx::query("INSERT OR REPLACE INTO ops (board_id, seq, bytes) VALUES (?, ?, ?)")
            .bind(&**board)
            .bind(*seq as i64)
            .bind(&bytes[..])
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await
}

async fn snapshot_writer(pool: SqlitePool, mut rx: mpsc::Receiver<SnapCmd>) {
    while let Some(cmd) = rx.recv().await {
        match cmd {
            SnapCmd::Flush(tx) => {
                let _ = tx.send(());
            }
            SnapCmd::Write {
                board,
                seq,
                bytes,
                prune_through,
            } => {
                let wrote = with_retry("sqlite snapshot write", || async {
                    let mut tx = pool.begin().await?;
                    sqlx::query(
                        "INSERT OR REPLACE INTO snapshots (board_id, seq, bytes) VALUES (?, ?, ?)",
                    )
                    .bind(&*board)
                    .bind(seq as i64)
                    .bind(bytes.as_slice())
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query("DELETE FROM snapshots WHERE board_id = ? AND seq < ?")
                        .bind(&*board)
                        .bind(seq as i64)
                        .execute(&mut *tx)
                        .await?;
                    tx.commit().await
                })
                .await;
                // Prune only once the snapshot covering those ops is committed.
                if let (true, Some(p)) = (wrote, prune_through) {
                    with_retry("sqlite op prune", || async {
                        sqlx::query("DELETE FROM ops WHERE board_id = ? AND seq <= ?")
                            .bind(&*board)
                            .bind(p as i64)
                            .execute(&pool)
                            .await
                            .map(|_| ())
                    })
                    .await;
                }
            }
        }
    }
}

async fn checkpointer(pool: SqlitePool) {
    let mut tick = tokio::time::interval(CHECKPOINT_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        // PASSIVE never blocks writers or readers; it copies what it can.
        if let Err(e) = sqlx::query("PRAGMA wal_checkpoint(PASSIVE)")
            .execute(&pool)
            .await
        {
            tracing::warn!(error = %e, "WAL checkpoint failed");
        }
    }
}
