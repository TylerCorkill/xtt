//! Runtime configuration (env vars with sensible defaults).

use crate::host::PublicOrigin;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Config {
    /// `XTT_ADDR` (default 127.0.0.1:8080).
    pub addr: SocketAddr,
    /// `XTT_WEB_DIR` (default `web`): static client files.
    pub web_dir: PathBuf,
    /// `XTT_DB` (default `./xtt.db`): SQLite file path.
    pub db_path: PathBuf,
    /// Snapshot policy. A snapshot is written once the op bytes logged since the last one
    /// reach `snapshot_log_ratio` × the last snapshot's size (and at least
    /// `snapshot_min_log_bytes`), or after `snapshot_every` op batches (`XTT_SNAPSHOT_EVERY`),
    /// but never more often than every `snapshot_min_interval` (`XTT_SNAPSHOT_SECS`). A dirty
    /// board is always snapshotted when it closes.
    pub snapshot_every: u64,
    pub snapshot_min_interval: Duration,
    pub snapshot_log_ratio: f64,
    pub snapshot_min_log_bytes: usize,
    /// Op batches retained (on disk, and in memory up to `retain_bytes`) for `Sync::Delta`
    /// (`XTT_RETAIN_OPS`).
    pub retain_ops: u64,
    /// Byte budget of the in-memory op log; a client further behind gets a snapshot.
    pub retain_bytes: usize,
    /// Evict a board with no peers after this long (`XTT_BOARD_IDLE_SECS`).
    pub board_idle_evict: Duration,
    /// Close a connection that sent nothing (not even a WS pong) for this long (`XTT_CONN_IDLE_SECS`).
    pub conn_idle_timeout: Duration,
    /// Server → client WS ping interval.
    pub ping_interval: Duration,
    /// First frame (Hello) must arrive within this.
    pub hello_timeout: Duration,
    /// Outbound queue per peer, in bytes of queued frames. A peer whose queue would exceed
    /// it is dropped (it reconnects and resyncs). A frame into an empty queue (e.g. a large
    /// Welcome) is always accepted.
    pub peer_queue_bytes: usize,
    /// Cap on queued frames per peer, which bounds the overhead of many tiny frames.
    pub peer_queue_frames: usize,
    /// Token bucket: sustained messages/second per connection.
    pub rate_per_sec: f64,
    /// Token bucket: burst size.
    pub rate_burst: f64,
    /// Presence is fanned out in one batch per board per tick (`XTT_PRESENCE_TICK_MS`).
    /// Matches the client's ~30 Hz presence throttle.
    pub presence_tick: Duration,
    /// `XTT_PUBLIC_ORIGIN` (e.g. `https://xtt.me`, default unset): when set, other hosts are
    /// redirected or refused and WebSocket `Origin` must match. See `host.rs`.
    pub public_origin: Option<PublicOrigin>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            addr: "127.0.0.1:8080".parse().unwrap(),
            web_dir: "web".into(),
            db_path: "xtt.db".into(),
            snapshot_every: 20_000,
            snapshot_min_interval: Duration::from_secs(30),
            snapshot_log_ratio: 0.5,
            snapshot_min_log_bytes: 256 << 10,
            retain_ops: 1000,
            retain_bytes: 32 << 20,
            board_idle_evict: Duration::from_secs(60),
            conn_idle_timeout: Duration::from_secs(60),
            ping_interval: Duration::from_secs(20),
            hello_timeout: Duration::from_secs(10),
            peer_queue_bytes: 16 << 20,
            peer_queue_frames: 4096,
            rate_per_sec: 60.0,
            rate_burst: 120.0,
            presence_tick: Duration::from_millis(33),
            public_origin: None,
        }
    }
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let mut c = Self::default();
        if let Ok(v) = std::env::var("XTT_ADDR") {
            c.addr = v
                .parse()
                .map_err(|e| anyhow::anyhow!("XTT_ADDR={v}: {e}"))?;
        }
        if let Ok(v) = std::env::var("XTT_WEB_DIR") {
            c.web_dir = v.into();
        }
        if let Ok(v) = std::env::var("XTT_DB") {
            c.db_path = v.into();
        }
        if let Some(v) = env_num("XTT_SNAPSHOT_EVERY")? {
            c.snapshot_every = v.max(1);
        }
        if let Some(v) = env_num("XTT_SNAPSHOT_SECS")? {
            c.snapshot_min_interval = Duration::from_secs(v);
        }
        if let Some(v) = env_num("XTT_RETAIN_OPS")? {
            c.retain_ops = v;
        }
        if let Some(v) = env_num("XTT_BOARD_IDLE_SECS")? {
            c.board_idle_evict = Duration::from_secs(v);
        }
        if let Some(v) = env_num("XTT_PRESENCE_TICK_MS")? {
            c.presence_tick = Duration::from_millis(v.max(1));
        }
        if let Some(v) = env_num("XTT_CONN_IDLE_SECS")? {
            c.conn_idle_timeout = Duration::from_secs(v.max(1));
        }
        if let Ok(v) = std::env::var("XTT_PUBLIC_ORIGIN")
            && !v.trim().is_empty()
        {
            c.public_origin = Some(
                PublicOrigin::parse(&v).map_err(|e| anyhow::anyhow!("XTT_PUBLIC_ORIGIN={e}"))?,
            );
        }
        Ok(c)
    }
}

fn env_num(key: &str) -> anyhow::Result<Option<u64>> {
    match std::env::var(key) {
        Ok(v) => Ok(Some(
            v.parse().map_err(|e| anyhow::anyhow!("{key}={v}: {e}"))?,
        )),
        Err(_) => Ok(None),
    }
}
