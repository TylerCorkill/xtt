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
//! an encoded `Document` per snapshot, tagged with its storage `format`); `load` returns them
//! undecoded.

use crate::acl::{Acl, UserId, Visibility};
use crate::legacy::SNAPSHOT_FORMAT;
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
        format INTEGER NOT NULL DEFAULT 1,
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
    // TOTP (see `accounts/totp.rs`). `secret_enc` is sealed with `XTT_SECRET_KEY`; the row
    // exists but is `enabled = 0` between setup and the first good code. `last_step` is the
    // last accepted time step, so a code can't be used twice.
    "CREATE TABLE IF NOT EXISTS totp (
        user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
        secret_enc BLOB NOT NULL,
        enabled INTEGER NOT NULL DEFAULT 0,
        last_step INTEGER NOT NULL DEFAULT 0
    )",
    // sha256 of each normalized code; they're random enough not to need a slow hash.
    "CREATE TABLE IF NOT EXISTS recovery_codes (
        user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        code_hash BLOB NOT NULL,
        used_at INTEGER NULL,
        PRIMARY KEY (user_id, code_hash)
    )",
    // Board ownership (see `acl.rs`). No row: unowned and public.
    "CREATE TABLE IF NOT EXISTS boards (
        board_id TEXT PRIMARY KEY,
        owner_id INTEGER NOT NULL REFERENCES users(id),
        visibility TEXT NOT NULL DEFAULT 'private' CHECK (visibility IN ('private', 'public')),
        created_at INTEGER NOT NULL
    )",
    "CREATE INDEX IF NOT EXISTS boards_owner ON boards(owner_id)",
    "CREATE TABLE IF NOT EXISTS board_members (
        board_id TEXT NOT NULL REFERENCES boards(board_id) ON DELETE CASCADE,
        user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        added_at INTEGER NOT NULL,
        PRIMARY KEY (board_id, user_id)
    )",
    "CREATE INDEX IF NOT EXISTS board_members_user ON board_members(user_id)",
    // Invite links (see `accounts/boards.rs`). Only the token's sha256 is stored.
    "CREATE TABLE IF NOT EXISTS board_invites (
        token_hash BLOB PRIMARY KEY,
        board_id TEXT NOT NULL REFERENCES boards(board_id) ON DELETE CASCADE,
        created_by INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        created_at INTEGER NOT NULL,
        expires_at INTEGER NOT NULL,
        revoked INTEGER NOT NULL DEFAULT 0
    )",
    "CREATE INDEX IF NOT EXISTS board_invites_board ON board_invites(board_id)",
    // Thumbnails (see `thumbnail.rs`), for owned boards only. `seq` is the board seq the
    // SVG was drawn at; NULL `svg` means the board was empty then.
    "CREATE TABLE IF NOT EXISTS board_thumbnails (
        board_id TEXT PRIMARY KEY REFERENCES boards(board_id) ON DELETE CASCADE,
        seq INTEGER NOT NULL,
        svg BLOB NULL,
        updated_at INTEGER NOT NULL
    )",
];

/// Columns added to `boards` after it first shipped: (name, `ALTER TABLE` to add it).
/// `title` is the owner's name for the board (NULL: untitled); `edited_at` is when an op
/// was last committed (NULL: never edited since this column existed).
const BOARDS_COLUMNS: &[(&str, &str)] = &[
    ("title", "ALTER TABLE boards ADD COLUMN title TEXT NULL"),
    ("edited_at", "ALTER TABLE boards ADD COLUMN edited_at INTEGER NULL"),
];

/// Created after `BOARDS_COLUMNS` exist.
const BOARDS_INDEXES: &[&str] = &["CREATE INDEX IF NOT EXISTS boards_owner_edited ON boards(owner_id, edited_at)"];

/// Databases created before snapshot formats existed lack the column; their rows are format 1.
const ADD_FORMAT: &str = "ALTER TABLE snapshots ADD COLUMN format INTEGER NOT NULL DEFAULT 1";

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
    /// Storage format of `snapshot` (see `legacy.rs`); meaningless without one.
    pub snapshot_format: i64,
    /// Owner, visibility and members; None for an unowned (public) board.
    pub acl: Option<Acl>,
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
    /// Record `owner` as the board's owner (private) unless it already has one. `done`
    /// gets whether this claim was recorded.
    ClaimBoard {
        board: Arc<str>,
        owner: UserId,
        created_at: i64,
        done: oneshot::Sender<bool>,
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
        /// The board's thumbnail at `seq`, for an owned board (`Some(None)`: it's empty).
        thumbnail: Option<Option<String>>,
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
        let has_format: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM pragma_table_info('snapshots') WHERE name = 'format'",
        )
        .fetch_one(&pool)
        .await
        .context("inspect schema")?;
        if has_format == 0 {
            sqlx::query(ADD_FORMAT)
                .execute(&pool)
                .await
                .context("add snapshots.format")?;
        }
        for (col, alter) in BOARDS_COLUMNS {
            let has: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pragma_table_info('boards') WHERE name = ?")
                .bind(col)
                .fetch_one(&pool)
                .await
                .context("inspect schema")?;
            if has == 0 {
                sqlx::query(*alter)
                    .execute(&pool)
                    .await
                    .with_context(|| format!("add boards.{col}"))?;
            }
        }
        for stmt in BOARDS_INDEXES {
            sqlx::query(*stmt).execute(&pool).await.context("create schema")?;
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
        // The semaphore is never closed.
        let permit = self.op_bytes.clone().acquire_many_owned(n).await.expect("op budget semaphore");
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

    /// Queue a snapshot (and, for an owned board, its thumbnail) from a blocking
    /// (non-async) thread.
    pub fn snapshot_blocking(
        &self,
        board: Arc<str>,
        seq: u64,
        bytes: Vec<u8>,
        prune_through: Option<u64>,
        thumbnail: Option<Option<String>>,
    ) {
        let cmd = SnapCmd::Write {
            board,
            seq,
            bytes,
            prune_through,
            thumbnail,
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

    /// Queue a claim of `board` for `owner` on the op writer. The receiver resolves to
    /// true once the `boards` row is committed, false if it wasn't written (failure, or
    /// the board already had an owner).
    pub async fn claim_board(&self, board: Arc<str>, owner: UserId, created_at: i64) -> oneshot::Receiver<bool> {
        let (done, rx) = oneshot::channel();
        let cmd = OpCmd::ClaimBoard {
            board,
            owner,
            created_at,
            done,
        };
        if self.ops_tx.send(cmd).await.is_err() {
            tracing::error!("store writer gone; claim dropped");
        }
        rx
    }

    /// A board's ACL (None: unowned).
    pub async fn board_acl(&self, board: &str) -> sqlx::Result<Option<Acl>> {
        let Some(row) = sqlx::query("SELECT owner_id, visibility FROM boards WHERE board_id = ?")
            .bind(board)
            .fetch_optional(&self.pool)
            .await?
        else {
            return Ok(None);
        };
        let members: Vec<i64> = sqlx::query_scalar("SELECT user_id FROM board_members WHERE board_id = ?")
            .bind(board)
            .fetch_all(&self.pool)
            .await?;
        let visibility: String = row.try_get(1)?;
        Ok(Some(Acl {
            owner: row.try_get(0)?,
            visibility: Visibility::parse(&visibility),
            members: members.into_iter().collect(),
        }))
    }

    /// Delete everything stored for `board`: ops, snapshots, invites, members and the
    /// `boards` row, in one transaction. Only the board's actor calls this, after
    /// flushing its own queued writes.
    pub async fn delete_board(&self, board: &str) -> sqlx::Result<()> {
        let mut tx = self.pool.begin().await?;
        for stmt in [
            "DELETE FROM ops WHERE board_id = ?",
            "DELETE FROM snapshots WHERE board_id = ?",
            "DELETE FROM board_invites WHERE board_id = ?",
            "DELETE FROM board_members WHERE board_id = ?",
            "DELETE FROM board_thumbnails WHERE board_id = ?",
            "DELETE FROM boards WHERE board_id = ?",
        ] {
            sqlx::query(stmt).bind(board).execute(&mut *tx).await?;
        }
        tx.commit().await
    }

    /// The stored thumbnail: `(seq, svg)`, where a None svg means the board was empty at
    /// `seq`. None if none was stored.
    pub async fn thumbnail(&self, board: &str) -> sqlx::Result<Option<(u64, Option<String>)>> {
        let row = sqlx::query("SELECT seq, svg FROM board_thumbnails WHERE board_id = ?")
            .bind(board)
            .fetch_optional(&self.pool)
            .await?;
        let Some(row) = row else { return Ok(None) };
        let seq: i64 = row.try_get(0)?;
        let svg: Option<Vec<u8>> = row.try_get(1)?;
        Ok(Some((seq as u64, svg.map(|b| String::from_utf8_lossy(&b).into_owned()))))
    }

    /// Store a thumbnail drawn at `seq` unless a newer one is stored. Owned boards only:
    /// a no-op for a board with no `boards` row.
    pub async fn put_thumbnail(&self, board: &str, seq: u64, svg: Option<&str>) -> sqlx::Result<()> {
        put_thumbnail(&self.pool, board, seq, svg).await
    }

    /// Read a board's ACL, latest snapshot and retained ops (undecoded).
    pub async fn load(&self, board: &str) -> anyhow::Result<Loaded> {
        let acl = self.board_acl(board).await?;
        let snap = sqlx::query(
            "SELECT seq, bytes, format FROM snapshots WHERE board_id = ? ORDER BY seq DESC LIMIT 1",
        )
        .bind(board)
        .fetch_optional(&self.pool)
        .await?;
        let mut snapshot_format = SNAPSHOT_FORMAT;
        let snapshot = match snap {
            Some(row) => {
                let seq: i64 = row.try_get("seq")?;
                let bytes: Vec<u8> = row.try_get("bytes")?;
                snapshot_format = row.try_get("format")?;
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
        Ok(Loaded {
            snapshot,
            ops,
            snapshot_format,
            acl,
        })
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
        let mut claims = Vec::new();
        for cmd in buf.drain(..) {
            match cmd {
                OpCmd::Flush(tx) => flushes.push(tx),
                OpCmd::ClaimBoard {
                    board,
                    owner,
                    created_at,
                    done,
                } => claims.push((board, owner, created_at, done)),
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
                d.send_modify(|cur| *cur = (*cur).max(seq));
            }
        }
        // A claim happens at seq 0, before the board has any ops, so it needn't be ordered
        // against the appends in this group.
        for (board, owner, created_at, done) in claims {
            let _ = done.send(claim(&pool, &board, owner, created_at).await);
        }
        for f in flushes {
            let _ = f.send(());
        }
    }
}

/// `INSERT OR IGNORE` the board's owner row, retrying a busy DB. True if it was inserted.
async fn claim(pool: &SqlitePool, board: &str, owner: UserId, created_at: i64) -> bool {
    for attempt in 0..3 {
        let r = sqlx::query(
            "INSERT OR IGNORE INTO boards (board_id, owner_id, visibility, created_at) VALUES (?, ?, ?, ?)",
        )
        .bind(board)
        .bind(owner)
        .bind(Visibility::Private.as_str())
        .bind(created_at)
        .execute(pool)
        .await;
        match r {
            Ok(r) if r.rows_affected() == 1 => return true,
            Ok(_) => {
                tracing::error!(board_id = board, "claim ignored: board already has an owner");
                return false;
            }
            Err(e) if attempt < 2 => {
                tracing::warn!(error = %e, attempt, "sqlite board claim failed; retrying");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(e) => tracing::error!(error = %e, "sqlite board claim failed"),
        }
    }
    false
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
    // Last edited, for the boards list (unowned boards have no row: a no-op).
    let now = crate::accounts::session::now_secs();
    let mut seen: Vec<&str> = Vec::new();
    for (board, ..) in writes {
        if seen.contains(&&**board) {
            continue;
        }
        seen.push(board);
        sqlx::query("UPDATE boards SET edited_at = ? WHERE board_id = ?")
            .bind(now)
            .bind(&**board)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await
}

async fn put_thumbnail(pool: &SqlitePool, board: &str, seq: u64, svg: Option<&str>) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO board_thumbnails (board_id, seq, svg, updated_at)
         SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM boards WHERE board_id = ?1)
         ON CONFLICT (board_id) DO UPDATE SET seq = excluded.seq, svg = excluded.svg,
             updated_at = excluded.updated_at
           WHERE excluded.seq >= board_thumbnails.seq",
    )
    .bind(board)
    .bind(seq as i64)
    .bind(svg.map(str::as_bytes))
    .bind(crate::accounts::session::now_secs())
    .execute(pool)
    .await
    .map(|_| ())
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
                thumbnail,
            } => {
                if let Some(svg) = &thumbnail {
                    with_retry("sqlite thumbnail write", || async {
                        put_thumbnail(&pool, &board, seq, svg.as_deref()).await
                    })
                    .await;
                }
                let wrote = with_retry("sqlite snapshot write", || async {
                    let mut tx = pool.begin().await?;
                    sqlx::query(
                        "INSERT OR REPLACE INTO snapshots (board_id, seq, bytes, format) VALUES (?, ?, ?, ?)",
                    )
                    .bind(&*board)
                    .bind(seq as i64)
                    .bind(bytes.as_slice())
                    .bind(SNAPSHOT_FORMAT)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy::{decode_snapshot, encode_v1, sample_doc};

    /// A database written by a protocol-1 server (no `format` column, format-1 snapshot)
    /// opens, loads the same document, and flags the snapshot for rewriting.
    #[tokio::test]
    async fn opens_a_protocol_1_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        let doc = sample_doc();
        {
            let opts = SqliteConnectOptions::new().filename(&path).create_if_missing(true);
            let pool = SqlitePoolOptions::new().connect_with(opts).await.unwrap();
            for stmt in [
                "CREATE TABLE ops (board_id TEXT NOT NULL, seq INTEGER NOT NULL, bytes BLOB NOT NULL, PRIMARY KEY (board_id, seq))",
                "CREATE TABLE snapshots (board_id TEXT NOT NULL, seq INTEGER NOT NULL, bytes BLOB NOT NULL, PRIMARY KEY (board_id, seq))",
            ] {
                sqlx::query(stmt).execute(&pool).await.unwrap();
            }
            sqlx::query("INSERT INTO snapshots (board_id, seq, bytes) VALUES ('b', 5, ?)")
                .bind(encode_v1(&doc))
                .execute(&pool)
                .await
                .unwrap();
            pool.close().await;
        }
        let store = Store::open(&path).await.unwrap();
        let loaded = store.load("b").await.unwrap();
        assert_eq!(loaded.snapshot_format, 1);
        let (seq, bytes) = loaded.snapshot.unwrap();
        let got = decode_snapshot(loaded.snapshot_format, &bytes).unwrap();
        assert_eq!((seq, &got), (5, &doc));

        // Rewritten at the same seq in the current format (from a blocking thread, as the
        // board actor does).
        let s2 = store.clone();
        let bytes = postcard::to_allocvec(&got).unwrap();
        tokio::task::spawn_blocking(move || s2.snapshot_blocking("b".into(), 5, bytes, None, None))
            .await
            .unwrap();
        store.flush().await;
        let loaded = store.load("b").await.unwrap();
        assert_eq!(loaded.snapshot_format, SNAPSHOT_FORMAT);
        let (seq, bytes) = loaded.snapshot.unwrap();
        assert_eq!((seq, decode_snapshot(SNAPSHOT_FORMAT, &bytes).unwrap()), (5, doc));
        store.close().await;
        // Reopening an already-migrated schema is fine.
        Store::open(&path).await.unwrap().close().await;
    }

    #[tokio::test]
    async fn open_reports_what_failed() {
        let dir = tempfile::tempdir().unwrap();
        let e = Store::open(&dir.path().join("missing/x.db")).await.err().unwrap();
        assert!(format!("{e:#}").contains("open sqlite db"), "{e:#}");

        // A `boards` table whose `title` column the migration doesn't recognise (SQLite
        // compares column names without case): adding it again fails.
        let path = dir.path().join("odd.db");
        {
            let opts = SqliteConnectOptions::new().filename(&path).create_if_missing(true);
            let pool = SqlitePoolOptions::new().connect_with(opts).await.unwrap();
            sqlx::query("CREATE TABLE boards (board_id TEXT PRIMARY KEY, owner_id INTEGER, visibility TEXT, created_at INTEGER, TITLE TEXT)")
                .execute(&pool)
                .await
                .unwrap();
            pool.close().await;
        }
        let e = Store::open(&path).await.err().unwrap();
        assert!(format!("{e:#}").contains("add boards.title"), "{e:#}");
    }

    /// After `close`, queued work is dropped (and logged) instead of hanging or panicking.
    #[tokio::test]
    async fn a_closed_store_drops_writes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("t.db")).await.unwrap();
        store.close().await;
        let (durable, _) = watch::channel(0);
        store.append("b".into(), 1, Bytes::from_static(b"x"), Arc::new(durable)).await;
        let s2 = store.clone();
        tokio::task::spawn_blocking(move || s2.snapshot_blocking("b".into(), 1, vec![1], None, None)).await.unwrap();
        let done = store.claim_board("b".into(), 1, 0).await;
        assert!(done.await.is_err());
        store.flush().await;
        // A second close finds the pool closed.
        store.close().await;
    }

    /// The writer tasks end once every sender is gone; the checkpointer keeps going past
    /// a failed checkpoint.
    #[tokio::test]
    async fn background_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("t.db")).await.unwrap();
        let pool = store.pool().clone();
        let (tx, rx) = mpsc::channel(1);
        drop(tx);
        op_writer(pool.clone(), rx).await;
        let (tx, rx) = mpsc::channel(1);
        drop(tx);
        snapshot_writer(pool.clone(), rx).await;
        store.close().await;
        let ticking = tokio::time::timeout(Duration::from_millis(100), checkpointer(pool)).await;
        assert!(ticking.is_err());
    }

    #[tokio::test]
    async fn retries_give_up_after_three_attempts() {
        let mut calls = 0;
        let ok = with_retry("test write", || {
            calls += 1;
            async { Err(sqlx::Error::PoolTimedOut) }
        })
        .await;
        assert!(!ok);
        assert_eq!(calls, 3);
    }

    #[tokio::test]
    async fn claims_and_grouped_appends() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("t.db")).await.unwrap();
        let pool = store.pool().clone();
        sqlx::query("INSERT INTO users (id, display_name, created_at) VALUES (1, 'Ann', 0)").execute(&pool).await.unwrap();
        assert!(claim(&pool, "b", 1, 0).await);
        // Already owned: not claimed again.
        assert!(!claim(&pool, "b", 1, 0).await);

        // Two batches of one board in one group: `edited_at` is set once.
        let budget = Arc::new(Semaphore::new(2));
        let (durable, _) = watch::channel(0);
        let durable = Arc::new(durable);
        let row = |seq| -> AppendRow { ("b".into(), seq, Bytes::from_static(b"x"), durable.clone(), budget.clone().try_acquire_owned().unwrap()) };
        commit_ops(&pool, &[row(1), row(2)]).await.unwrap();
        assert_eq!(store.load("b").await.unwrap().ops.len(), 2);

        // A claim that can't be written at all.
        sqlx::query("ALTER TABLE boards RENAME TO gone").execute(&pool).await.unwrap();
        assert!(!claim(&pool, "c", 1, 0).await);
        store.close().await;
    }
}
