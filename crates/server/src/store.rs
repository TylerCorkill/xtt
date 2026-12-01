//! SQLite persistence: an append-only op log plus periodic snapshots per board.
//!
//! All writes go through one background writer task (group commit across boards), so
//! board actors never await the disk. After each commit the writer bumps the board's
//! `durable` watch, which is what lets the actor release Acks / RemoteOps.

use crate::legacy::{SNAPSHOT_FORMAT, decode_snapshot};
use anyhow::Context;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};
use xtt_doc::{Document, Op};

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
];

/// Databases created before snapshot formats existed lack the column; their rows are format 1.
const ADD_FORMAT: &str = "ALTER TABLE snapshots ADD COLUMN format INTEGER NOT NULL DEFAULT 1";

/// What a board looks like on disk.
#[derive(Debug, Default)]
pub struct Loaded {
    /// Latest snapshot (seq, full document incl. tombstones).
    pub snapshot: Option<(u64, Document)>,
    /// Every retained op batch in ascending seq order (may include batches ≤ snapshot seq,
    /// kept for delta sync).
    pub ops: Vec<(u64, Vec<Op>)>,
    /// The snapshot is in an older format (see `legacy.rs`).
    pub stale_snapshot: bool,
}

pub enum WriteCmd {
    Append {
        board: Arc<str>,
        seq: u64,
        bytes: Vec<u8>,
        durable: Arc<watch::Sender<u64>>,
    },
    Snapshot {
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
    tx: mpsc::UnboundedSender<WriteCmd>,
    writer: Arc<tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>,
}

impl Store {
    pub async fn open(path: &Path) -> anyhow::Result<Self> {
        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(std::time::Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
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
        let (tx, rx) = mpsc::unbounded_channel();
        let writer = tokio::spawn(writer_task(pool.clone(), rx));
        Ok(Self {
            pool,
            tx,
            writer: Arc::new(tokio::sync::Mutex::new(Some(writer))),
        })
    }

    /// Queue a write; never blocks. Silently dropped after `close`.
    pub fn write(&self, cmd: WriteCmd) {
        if self.tx.send(cmd).is_err() {
            tracing::error!("store writer gone; write dropped");
        }
    }

    /// Wait until every write queued before this call is committed.
    pub async fn flush(&self) {
        let (tx, rx) = oneshot::channel();
        self.write(WriteCmd::Flush(tx));
        let _ = rx.await;
    }

    pub async fn load(&self, board: &str) -> anyhow::Result<Loaded> {
        let snap = sqlx::query(
            "SELECT seq, bytes, format FROM snapshots WHERE board_id = ? ORDER BY seq DESC LIMIT 1",
        )
        .bind(board)
        .fetch_optional(&self.pool)
        .await?;
        let mut stale_snapshot = false;
        let snapshot = match snap {
            Some(row) => {
                let seq: i64 = row.try_get("seq")?;
                let bytes: Vec<u8> = row.try_get("bytes")?;
                let format: i64 = row.try_get("format")?;
                let doc = decode_snapshot(format, &bytes)
                    .with_context(|| format!("decode snapshot seq {seq} (format {format})"))?;
                stale_snapshot = format != SNAPSHOT_FORMAT;
                Some((seq as u64, doc))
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
            let batch: Vec<Op> =
                postcard_decode(&bytes).with_context(|| format!("decode ops seq {seq}"))?;
            ops.push((seq as u64, batch));
        }
        Ok(Loaded {
            snapshot,
            ops,
            stale_snapshot,
        })
    }

    /// Flush and stop the writer, then close the pool.
    pub async fn close(&self) {
        self.flush().await;
        if let Some(h) = self.writer.lock().await.take() {
            h.abort();
            let _ = h.await;
        }
        self.pool.close().await;
    }
}

/// Snapshots/op batches can exceed the wire frame limit, so decode without that check.
fn postcard_decode<'a, T: serde::Deserialize<'a>>(bytes: &'a [u8]) -> anyhow::Result<T> {
    Ok(postcard::from_bytes(bytes)?)
}

const MAX_GROUP: usize = 512;

async fn writer_task(pool: SqlitePool, mut rx: mpsc::UnboundedReceiver<WriteCmd>) {
    let mut buf = Vec::with_capacity(MAX_GROUP);
    while rx.recv_many(&mut buf, MAX_GROUP).await > 0 {
        let mut flushes = Vec::new();
        let mut durable: HashMap<Arc<str>, (u64, Arc<watch::Sender<u64>>)> = HashMap::new();
        let mut writes = Vec::new();
        for cmd in buf.drain(..) {
            match cmd {
                WriteCmd::Flush(tx) => flushes.push(tx),
                other => writes.push(other),
            }
        }
        if !writes.is_empty() {
            let mut attempt = 0;
            loop {
                match commit(&pool, &writes).await {
                    Ok(()) => break,
                    Err(e) if attempt < 2 => {
                        attempt += 1;
                        tracing::warn!(error = %e, attempt, "sqlite commit failed; retrying");
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                    Err(e) => {
                        // Don't stall boards forever; data in this group is lost.
                        tracing::error!(error = %e, n = writes.len(), "sqlite commit failed; dropping writes");
                        break;
                    }
                }
            }
            for w in writes {
                if let WriteCmd::Append {
                    board,
                    seq,
                    durable: d,
                    ..
                } = w
                {
                    let e = durable.entry(board).or_insert((seq, d));
                    e.0 = e.0.max(seq);
                }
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

async fn commit(pool: &SqlitePool, writes: &[WriteCmd]) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for w in writes {
        match w {
            WriteCmd::Append {
                board, seq, bytes, ..
            } => {
                sqlx::query("INSERT OR REPLACE INTO ops (board_id, seq, bytes) VALUES (?, ?, ?)")
                    .bind(&**board)
                    .bind(*seq as i64)
                    .bind(bytes.as_slice())
                    .execute(&mut *tx)
                    .await?;
            }
            WriteCmd::Snapshot {
                board,
                seq,
                bytes,
                prune_through,
            } => {
                sqlx::query(
                    "INSERT OR REPLACE INTO snapshots (board_id, seq, bytes, format) VALUES (?, ?, ?, ?)",
                )
                .bind(&**board)
                .bind(*seq as i64)
                .bind(bytes.as_slice())
                .bind(SNAPSHOT_FORMAT)
                .execute(&mut *tx)
                .await?;
                sqlx::query("DELETE FROM snapshots WHERE board_id = ? AND seq < ?")
                    .bind(&**board)
                    .bind(*seq as i64)
                    .execute(&mut *tx)
                    .await?;
                if let Some(p) = prune_through {
                    sqlx::query("DELETE FROM ops WHERE board_id = ? AND seq <= ?")
                        .bind(&**board)
                        .bind(*p as i64)
                        .execute(&mut *tx)
                        .await?;
                }
            }
            WriteCmd::Flush(_) => {}
        }
    }
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy::{encode_v1, sample_doc};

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
        assert!(loaded.stale_snapshot);
        let (seq, got) = loaded.snapshot.unwrap();
        assert_eq!((seq, &got), (5, &doc));

        // Rewritten at the same seq in the current format.
        store.write(WriteCmd::Snapshot {
            board: "b".into(),
            seq: 5,
            bytes: postcard::to_allocvec(&got).unwrap(),
            prune_through: None,
        });
        store.flush().await;
        let loaded = store.load("b").await.unwrap();
        assert!(!loaded.stale_snapshot);
        assert_eq!(loaded.snapshot.unwrap(), (5, doc));
        store.close().await;
        // Reopening an already-migrated schema is fine.
        Store::open(&path).await.unwrap().close().await;
    }
}
