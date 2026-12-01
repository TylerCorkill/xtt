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
    /// `XTT_SECRET_KEY` (base64, 32 bytes): encrypts the OAuth state cookie and TOTP secrets.
    /// Required as soon as any sign-in method (a provider or dev login) is on.
    pub secret_key: Option<[u8; 32]>,
    /// `XTT_AUTH_BASE_URL`: where OAuth redirect URIs point. Defaults to `public_origin`.
    pub auth_base_url: Option<PublicOrigin>,
    /// `XTT_DEV_LOGIN=1`: `POST /auth/dev {name}` signs in as any name. For tests and e2e;
    /// refused at startup when `public_origin` is https.
    pub dev_login: bool,
    /// `XTT_ALLOW_SIGNUP` (default on): whether signing in with an identity the server hasn't
    /// seen creates a new account. When off, existing accounts can still sign in.
    pub allow_signup: bool,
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
            secret_key: None,
            auth_base_url: None,
            dev_login: false,
            allow_signup: true,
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
        if let Some(v) = env_nonempty("XTT_SECRET_KEY") {
            c.secret_key =
                Some(parse_secret_key(&v).map_err(|e| anyhow::anyhow!("XTT_SECRET_KEY: {e}"))?);
        }
        if let Some(v) = env_nonempty("XTT_AUTH_BASE_URL") {
            c.auth_base_url = Some(
                PublicOrigin::parse(&v).map_err(|e| anyhow::anyhow!("XTT_AUTH_BASE_URL={e}"))?,
            );
        }
        if let Some(v) = env_bool("XTT_DEV_LOGIN")? {
            c.dev_login = v;
        }
        if let Some(v) = env_bool("XTT_ALLOW_SIGNUP")? {
            c.allow_signup = v;
        }
        c.validate()?;
        Ok(c)
    }

    /// Refuse combinations that are unsafe to run with. `build_app` calls this too.
    pub fn validate(&self) -> anyhow::Result<()> {
        if self.dev_login {
            if self
                .public_origin
                .as_ref()
                .is_some_and(PublicOrigin::is_https)
            {
                anyhow::bail!("XTT_DEV_LOGIN is refused when XTT_PUBLIC_ORIGIN is https");
            }
            if self.secret_key.is_none() {
                anyhow::bail!("XTT_SECRET_KEY is required when a sign-in method is enabled");
            }
        }
        Ok(())
    }

    /// Where OAuth redirect URIs point: `auth_base_url`, else `public_origin`.
    pub fn auth_base_url(&self) -> Option<&PublicOrigin> {
        self.auth_base_url.as_ref().or(self.public_origin.as_ref())
    }

    /// Sign-in methods that are on, by provider name (as stored in `identities.provider`).
    pub fn enabled_providers(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.dev_login {
            v.push("dev");
        }
        v
    }

    /// Session cookies get `Secure` when the site is served over https.
    pub fn secure_cookies(&self) -> bool {
        self.public_origin
            .as_ref()
            .is_some_and(PublicOrigin::is_https)
    }
}

fn parse_secret_key(v: &str) -> Result<[u8; 32], String> {
    use base64::Engine;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE};
    let v = v.trim();
    let bytes = STANDARD
        .decode(v)
        .or_else(|_| URL_SAFE.decode(v))
        .map_err(|e| format!("not base64: {e}"))?;
    bytes
        .try_into()
        .map_err(|b: Vec<u8>| format!("expected 32 bytes, got {}", b.len()))
}

fn env_num(key: &str) -> anyhow::Result<Option<u64>> {
    match std::env::var(key) {
        Ok(v) => Ok(Some(
            v.parse().map_err(|e| anyhow::anyhow!("{key}={v}: {e}"))?,
        )),
        Err(_) => Ok(None),
    }
}

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn env_bool(key: &str) -> anyhow::Result<Option<bool>> {
    let Some(v) = env_nonempty(key) else {
        return Ok(None);
    };
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(Some(true)),
        "0" | "false" | "no" | "off" => Ok(Some(false)),
        _ => anyhow::bail!("{key}={v}: expected 1/0, true/false, yes/no or on/off"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_key_must_be_32_base64_bytes() {
        let k = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
        assert_eq!(parse_secret_key(k).unwrap()[31], 31);
        assert_eq!(
            parse_secret_key("AAECAw==").unwrap_err(),
            "expected 32 bytes, got 4"
        );
        assert!(parse_secret_key("not base64!").is_err());
    }

    #[test]
    fn dev_login_needs_a_key_and_no_https_origin() {
        let mut c = Config {
            dev_login: true,
            ..Default::default()
        };
        assert!(c.validate().is_err());
        c.secret_key = Some([0; 32]);
        assert!(c.validate().is_ok());
        c.public_origin = Some(PublicOrigin::parse("http://127.0.0.1:8081").unwrap());
        assert!(c.validate().is_ok());
        c.public_origin = Some(PublicOrigin::parse("https://xtt.me").unwrap());
        assert!(c.validate().is_err());
    }

    #[test]
    fn auth_base_url_defaults_to_public_origin() {
        let mut c = Config {
            public_origin: Some(PublicOrigin::parse("https://xtt.me").unwrap()),
            ..Default::default()
        };
        assert_eq!(c.auth_base_url().unwrap().origin(), "https://xtt.me");
        c.auth_base_url = Some(PublicOrigin::parse("https://auth.xtt.me").unwrap());
        assert_eq!(c.auth_base_url().unwrap().origin(), "https://auth.xtt.me");
    }
}
