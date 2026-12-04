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
    /// `XTT_ALLOW_UNOWNED_BOARDS` (default on): whether boards without an owner can be
    /// created and opened. Off: anonymous visitors must sign in, a signed-in user's new board
    /// is claimed (private) as usual, and existing unowned boards with data are refused.
    pub allow_unowned_boards: bool,
    /// `XTT_GITHUB_CLIENT_ID` / `XTT_GITHUB_CLIENT_SECRET`: sign in with GitHub.
    pub github: Option<GithubConfig>,
    /// `XTT_GOOGLE_CLIENT_ID` / `XTT_GOOGLE_CLIENT_SECRET`: sign in with Google.
    pub google: Option<OidcConfig>,
    /// `XTT_APPLE_CLIENT_ID` / `_TEAM_ID` / `_KEY_ID` / `_KEY_PATH`: sign in with Apple.
    pub apple: Option<AppleConfig>,
}

/// A string kept out of `Debug` output (client secrets, private keys).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// A GitHub OAuth app. The URLs default to github.com and are overridable for tests.
#[derive(Clone, Debug)]
pub struct GithubConfig {
    pub client_id: String,
    pub client_secret: Secret,
    pub auth_url: String,
    pub token_url: String,
    /// REST API base (`/user`, `/user/emails`).
    pub api_url: String,
}

impl GithubConfig {
    pub fn new(client_id: String, client_secret: String) -> Self {
        Self {
            client_id,
            client_secret: Secret(client_secret),
            auth_url: "https://github.com/login/oauth/authorize".into(),
            token_url: "https://github.com/login/oauth/access_token".into(),
            api_url: "https://api.github.com".into(),
        }
    }
}

/// An OpenID Connect client: Google, or Apple's endpoints (whose secret is built per
/// request; see `AppleConfig`). The URLs are overridable so tests can point at a mock.
#[derive(Clone, Debug)]
pub struct OidcConfig {
    pub client_id: String,
    pub client_secret: Secret,
    pub issuer: String,
    pub auth_url: String,
    pub token_url: String,
    pub jwks_url: String,
}

impl OidcConfig {
    pub fn google(client_id: String, client_secret: String) -> Self {
        Self {
            client_id,
            client_secret: Secret(client_secret),
            issuer: "https://accounts.google.com".into(),
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
            jwks_url: "https://www.googleapis.com/oauth2/v3/certs".into(),
        }
    }

    /// Apple's endpoints; `client_secret` is unused (it's a JWT signed per request).
    pub fn apple(client_id: String) -> Self {
        Self {
            client_id,
            client_secret: Secret::default(),
            issuer: "https://appleid.apple.com".into(),
            auth_url: "https://appleid.apple.com/auth/authorize".into(),
            token_url: "https://appleid.apple.com/auth/token".into(),
            jwks_url: "https://appleid.apple.com/auth/keys".into(),
        }
    }
}

/// Sign in with Apple. `oidc.client_id` is the Services ID; the client secret is an ES256
/// JWT signed per request with the `.p8` key (`key_pem`, read from `XTT_APPLE_KEY_PATH`).
#[derive(Clone, Debug)]
pub struct AppleConfig {
    pub oidc: OidcConfig,
    pub team_id: String,
    pub key_id: String,
    pub key_pem: Secret,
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
            allow_unowned_boards: true,
            github: None,
            google: None,
            apple: None,
        }
    }
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Builds the config from `get` (an env var lookup), so tests can pass a map.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let env = Env(&get);
        let mut c = Self::default();
        if let Some(v) = get("XTT_ADDR") {
            c.addr = v
                .parse()
                .map_err(|e| anyhow::anyhow!("XTT_ADDR={v}: {e}"))?;
        }
        if let Some(v) = get("XTT_WEB_DIR") {
            c.web_dir = v.into();
        }
        if let Some(v) = get("XTT_DB") {
            c.db_path = v.into();
        }
        if let Some(v) = env.num("XTT_SNAPSHOT_EVERY")? {
            c.snapshot_every = v.max(1);
        }
        if let Some(v) = env.num("XTT_SNAPSHOT_SECS")? {
            c.snapshot_min_interval = Duration::from_secs(v);
        }
        if let Some(v) = env.num("XTT_RETAIN_OPS")? {
            c.retain_ops = v;
        }
        if let Some(v) = env.num("XTT_BOARD_IDLE_SECS")? {
            c.board_idle_evict = Duration::from_secs(v);
        }
        if let Some(v) = env.num("XTT_PRESENCE_TICK_MS")? {
            c.presence_tick = Duration::from_millis(v.max(1));
        }
        if let Some(v) = env.num("XTT_CONN_IDLE_SECS")? {
            c.conn_idle_timeout = Duration::from_secs(v.max(1));
        }
        if let Some(v) = env.nonempty("XTT_PUBLIC_ORIGIN") {
            c.public_origin = Some(
                PublicOrigin::parse(&v).map_err(|e| anyhow::anyhow!("XTT_PUBLIC_ORIGIN={e}"))?,
            );
        }
        if let Some(v) = env.nonempty("XTT_SECRET_KEY") {
            c.secret_key =
                Some(parse_secret_key(&v).map_err(|e| anyhow::anyhow!("XTT_SECRET_KEY: {e}"))?);
        }
        if let Some(v) = env.nonempty("XTT_AUTH_BASE_URL") {
            c.auth_base_url = Some(
                PublicOrigin::parse(&v).map_err(|e| anyhow::anyhow!("XTT_AUTH_BASE_URL={e}"))?,
            );
        }
        if let Some(v) = env.bool("XTT_DEV_LOGIN")? {
            c.dev_login = v;
        }
        if let Some(v) = env.bool("XTT_ALLOW_SIGNUP")? {
            c.allow_signup = v;
        }
        if let Some(v) = env.bool("XTT_ALLOW_UNOWNED_BOARDS")? {
            c.allow_unowned_boards = v;
        }
        if let Some([id, secret]) =
            env.group(["XTT_GITHUB_CLIENT_ID", "XTT_GITHUB_CLIENT_SECRET"])?
        {
            c.github = Some(GithubConfig::new(id, secret));
        }
        if let Some([id, secret]) =
            env.group(["XTT_GOOGLE_CLIENT_ID", "XTT_GOOGLE_CLIENT_SECRET"])?
        {
            c.google = Some(OidcConfig::google(id, secret));
        }
        if let Some([id, team_id, key_id, key_path]) = env.group([
            "XTT_APPLE_CLIENT_ID",
            "XTT_APPLE_TEAM_ID",
            "XTT_APPLE_KEY_ID",
            "XTT_APPLE_KEY_PATH",
        ])? {
            let key_pem = std::fs::read_to_string(&key_path)
                .map_err(|e| anyhow::anyhow!("XTT_APPLE_KEY_PATH={key_path}: {e}"))?;
            c.apple = Some(AppleConfig {
                oidc: OidcConfig::apple(id),
                team_id,
                key_id,
                key_pem: Secret(key_pem),
            });
        }
        c.validate()?;
        Ok(c)
    }

    /// Refuse combinations that are unsafe to run with. `build_app` calls this too.
    pub fn validate(&self) -> anyhow::Result<()> {
        if self.dev_login
            && self
                .public_origin
                .as_ref()
                .is_some_and(PublicOrigin::is_https)
        {
            anyhow::bail!("XTT_DEV_LOGIN is refused when XTT_PUBLIC_ORIGIN is https");
        }
        let any_provider = self.github.is_some() || self.google.is_some() || self.apple.is_some();
        if (self.dev_login || any_provider) && self.secret_key.is_none() {
            anyhow::bail!("XTT_SECRET_KEY is required when a sign-in method is enabled");
        }
        if any_provider && self.auth_base_url().is_none() {
            anyhow::bail!(
                "XTT_AUTH_BASE_URL (or XTT_PUBLIC_ORIGIN) is required when an SSO provider is enabled"
            );
        }
        if let Some(apple) = &self.apple {
            crate::accounts::providers::apple_signing_key(apple)
                .map_err(|e| anyhow::anyhow!("XTT_APPLE_KEY_PATH: not an EC private key: {e}"))?;
            if !self.auth_base_url().is_some_and(PublicOrigin::is_https) {
                tracing::warn!("Sign in with Apple needs an https auth base URL");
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
        if self.github.is_some() {
            v.push("github");
        }
        if self.google.is_some() {
            v.push("google");
        }
        if self.apple.is_some() {
            v.push("apple");
        }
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

/// Typed reads over an env lookup.
struct Env<'a, F: Fn(&str) -> Option<String>>(&'a F);

impl<F: Fn(&str) -> Option<String>> Env<'_, F> {
    fn num(&self, key: &str) -> anyhow::Result<Option<u64>> {
        self.0(key)
            .map(|v| v.parse().map_err(|e| anyhow::anyhow!("{key}={v}: {e}")))
            .transpose()
    }

    fn nonempty(&self, key: &str) -> Option<String> {
        self.0(key).filter(|v| !v.trim().is_empty())
    }

    /// All of `keys` (each non-empty), or none of them. A partial set is a startup error, so
    /// a typo doesn't silently leave a provider off.
    fn group<const N: usize>(&self, keys: [&str; N]) -> anyhow::Result<Option<[String; N]>> {
        group(keys, keys.map(|k| self.nonempty(k)))
    }

    fn bool(&self, key: &str) -> anyhow::Result<Option<bool>> {
        let Some(v) = self.nonempty(key) else {
            return Ok(None);
        };
        match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(Some(true)),
            "0" | "false" | "no" | "off" => Ok(Some(false)),
            _ => anyhow::bail!("{key}={v}: expected 1/0, true/false, yes/no or on/off"),
        }
    }
}

fn group<const N: usize>(
    keys: [&str; N],
    vals: [Option<String>; N],
) -> anyhow::Result<Option<[String; N]>> {
    if vals.iter().all(Option::is_none) {
        return Ok(None);
    }
    if let Some(i) = vals.iter().position(Option::is_none) {
        let set: Vec<&str> = keys
            .iter()
            .zip(&vals)
            .filter(|(_, v)| v.is_some())
            .map(|(k, _)| *k)
            .collect();
        anyhow::bail!("{} is required when {} is set", keys[i], set.join(", "));
    }
    Ok(Some(vals.map(Option::unwrap_or_default)))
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
    fn providers_need_a_key_and_a_base_url() {
        let mut c = Config {
            google: Some(OidcConfig::google("id".into(), "secret".into())),
            ..Default::default()
        };
        assert!(c.validate().is_err());
        c.secret_key = Some([0; 32]);
        assert!(c.validate().is_err());
        c.auth_base_url = Some(PublicOrigin::parse("http://127.0.0.1:8080").unwrap());
        assert!(c.validate().is_ok());
        assert_eq!(c.enabled_providers(), ["google"]);
        c.github = Some(GithubConfig::new("id".into(), "secret".into()));
        c.dev_login = true;
        assert_eq!(c.enabled_providers(), ["github", "google", "dev"]);
    }

    #[test]
    fn provider_vars_are_all_or_nothing() {
        let k = ["A", "B"];
        assert!(group(k, [None, None]).unwrap().is_none());
        assert_eq!(
            group(k, [Some("a".into()), Some("b".into())]).unwrap(),
            Some(["a".to_string(), "b".to_string()])
        );
        let e = group(k, [Some("a".into()), None]).unwrap_err().to_string();
        assert_eq!(e, "B is required when A is set");
    }

    #[test]
    fn secrets_are_redacted_in_debug() {
        let g = GithubConfig::new("id".into(), "hunter2".into());
        assert!(!format!("{g:?}").contains("hunter2"));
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

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    const APPLE_P8: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/mock_apple_key.p8"
    );
    const NOT_A_P8: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/mock_apple_key.pub"
    );

    fn load(vars: &[(&str, &str)]) -> anyhow::Result<Config> {
        let map: std::collections::HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|k| map.get(k).cloned())
    }

    fn apple(path: &str) -> Vec<(&str, &str)> {
        vec![
            ("XTT_SECRET_KEY", KEY),
            ("XTT_APPLE_CLIENT_ID", "me.xtt.web"),
            ("XTT_APPLE_TEAM_ID", "TEAM"),
            ("XTT_APPLE_KEY_ID", "KID"),
            ("XTT_APPLE_KEY_PATH", path),
        ]
    }

    #[test]
    fn from_env_reads_the_process_env() {
        // Whatever this process's env holds, reading it must not panic.
        let _ = Config::from_env();
    }

    #[test]
    fn no_vars_give_the_defaults() {
        let c = load(&[]).unwrap();
        let d = Config::default();
        assert_eq!(c.addr, d.addr);
        assert_eq!(c.snapshot_every, d.snapshot_every);
        assert!(c.public_origin.is_none() && c.secret_key.is_none());
        assert!(!c.dev_login && c.allow_signup && c.allow_unowned_boards);
        assert!(c.enabled_providers().is_empty());
    }

    #[test]
    fn every_var_is_read() {
        let c = load(&[
            ("XTT_ADDR", "0.0.0.0:9000"),
            ("XTT_WEB_DIR", "/srv/web"),
            ("XTT_DB", "/data/x.db"),
            ("XTT_SNAPSHOT_EVERY", "0"),
            ("XTT_SNAPSHOT_SECS", "5"),
            ("XTT_RETAIN_OPS", "7"),
            ("XTT_BOARD_IDLE_SECS", "9"),
            ("XTT_PRESENCE_TICK_MS", "0"),
            ("XTT_CONN_IDLE_SECS", "0"),
            ("XTT_PUBLIC_ORIGIN", "http://localhost:9000"),
            ("XTT_SECRET_KEY", KEY),
            ("XTT_AUTH_BASE_URL", "http://auth.localhost"),
            ("XTT_DEV_LOGIN", " Yes "),
            ("XTT_ALLOW_SIGNUP", "off"),
            ("XTT_ALLOW_UNOWNED_BOARDS", "FALSE"),
            ("XTT_GITHUB_CLIENT_ID", "gh"),
            ("XTT_GITHUB_CLIENT_SECRET", "ghs"),
            ("XTT_GOOGLE_CLIENT_ID", "go"),
            ("XTT_GOOGLE_CLIENT_SECRET", "gos"),
            ("XTT_APPLE_CLIENT_ID", "me.xtt.web"),
            ("XTT_APPLE_TEAM_ID", "TEAM"),
            ("XTT_APPLE_KEY_ID", "KID"),
            ("XTT_APPLE_KEY_PATH", APPLE_P8),
        ])
        .unwrap();
        assert_eq!(c.addr, "0.0.0.0:9000".parse().unwrap());
        assert_eq!(c.web_dir, PathBuf::from("/srv/web"));
        assert_eq!(c.db_path, PathBuf::from("/data/x.db"));
        // Zero is clamped where it would mean "always" or "never".
        assert_eq!(c.snapshot_every, 1);
        assert_eq!(c.snapshot_min_interval, Duration::from_secs(5));
        assert_eq!(c.retain_ops, 7);
        assert_eq!(c.board_idle_evict, Duration::from_secs(9));
        assert_eq!(c.presence_tick, Duration::from_millis(1));
        assert_eq!(c.conn_idle_timeout, Duration::from_secs(1));
        assert_eq!(c.public_origin.unwrap().origin(), "http://localhost:9000");
        assert_eq!(c.secret_key.unwrap()[31], 31);
        assert_eq!(c.auth_base_url.unwrap().origin(), "http://auth.localhost");
        assert!(c.dev_login && !c.allow_signup && !c.allow_unowned_boards);
        assert_eq!(c.github.unwrap().client_secret.0, "ghs");
        assert_eq!(c.google.unwrap().client_id, "go");
        let a = c.apple.unwrap();
        assert_eq!((a.team_id.as_str(), a.key_id.as_str()), ("TEAM", "KID"));
        assert!(a.key_pem.0.contains("PRIVATE KEY"));
    }

    #[test]
    fn blank_optional_vars_are_unset() {
        let c = load(&[
            ("XTT_PUBLIC_ORIGIN", " "),
            ("XTT_SECRET_KEY", ""),
            ("XTT_DEV_LOGIN", ""),
            ("XTT_GITHUB_CLIENT_ID", ""),
        ])
        .unwrap();
        assert!(c.public_origin.is_none() && c.secret_key.is_none() && !c.dev_login);
        assert!(c.github.is_none());
    }

    #[test]
    fn apple_over_https_is_accepted() {
        let mut vars = apple(APPLE_P8);
        vars.push(("XTT_PUBLIC_ORIGIN", "https://xtt.me"));
        assert_eq!(load(&vars).unwrap().enabled_providers(), ["apple"]);
        // Plain http only warns: Apple refuses it, but local setups still start.
        let mut vars = apple(APPLE_P8);
        vars.push(("XTT_AUTH_BASE_URL", "http://127.0.0.1:8080"));
        assert!(load(&vars).unwrap().apple.is_some());
    }

    /// Each set of vars must fail startup with an error mentioning the given text.
    #[test]
    fn bad_vars_fail_startup() {
        let with_apple = |path: &'static str| {
            let mut v = apple(path);
            v.push(("XTT_AUTH_BASE_URL", "http://127.0.0.1:8080"));
            v
        };
        let cases: Vec<(Vec<(&str, &str)>, &str)> = vec![
            (vec![("XTT_ADDR", "nope")], "XTT_ADDR=nope"),
            (vec![("XTT_SNAPSHOT_EVERY", "-1")], "XTT_SNAPSHOT_EVERY=-1"),
            (vec![("XTT_SNAPSHOT_SECS", "x")], "XTT_SNAPSHOT_SECS=x"),
            (vec![("XTT_RETAIN_OPS", "1.5")], "XTT_RETAIN_OPS"),
            (vec![("XTT_BOARD_IDLE_SECS", "")], "XTT_BOARD_IDLE_SECS"),
            (
                vec![("XTT_PRESENCE_TICK_MS", "fast")],
                "XTT_PRESENCE_TICK_MS",
            ),
            (vec![("XTT_CONN_IDLE_SECS", "1e3")], "XTT_CONN_IDLE_SECS"),
            (vec![("XTT_PUBLIC_ORIGIN", "xtt.me")], "XTT_PUBLIC_ORIGIN="),
            (vec![("XTT_SECRET_KEY", "AAECAw==")], "expected 32 bytes"),
            (vec![("XTT_SECRET_KEY", "!!")], "not base64"),
            (
                vec![("XTT_AUTH_BASE_URL", "https://xtt.me/auth")],
                "XTT_AUTH_BASE_URL=",
            ),
            (vec![("XTT_DEV_LOGIN", "maybe")], "XTT_DEV_LOGIN=maybe"),
            (vec![("XTT_ALLOW_SIGNUP", "2")], "XTT_ALLOW_SIGNUP=2"),
            (
                vec![("XTT_ALLOW_UNOWNED_BOARDS", "y")],
                "XTT_ALLOW_UNOWNED_BOARDS=y",
            ),
            // Partial provider sets.
            (
                vec![("XTT_GITHUB_CLIENT_ID", "gh")],
                "XTT_GITHUB_CLIENT_SECRET is required when XTT_GITHUB_CLIENT_ID is set",
            ),
            (
                vec![("XTT_GOOGLE_CLIENT_SECRET", "s")],
                "XTT_GOOGLE_CLIENT_ID is required when XTT_GOOGLE_CLIENT_SECRET is set",
            ),
            (
                vec![("XTT_APPLE_CLIENT_ID", "id"), ("XTT_APPLE_KEY_ID", "k")],
                "XTT_APPLE_TEAM_ID is required when XTT_APPLE_CLIENT_ID, XTT_APPLE_KEY_ID is set",
            ),
            (
                with_apple("/nonexistent/key.p8"),
                "XTT_APPLE_KEY_PATH=/nonexistent",
            ),
            (with_apple(NOT_A_P8), "not an EC private key"),
            // Unsafe combinations.
            (
                vec![
                    ("XTT_DEV_LOGIN", "1"),
                    ("XTT_SECRET_KEY", KEY),
                    ("XTT_PUBLIC_ORIGIN", "https://xtt.me"),
                ],
                "XTT_DEV_LOGIN is refused",
            ),
            (vec![("XTT_DEV_LOGIN", "1")], "XTT_SECRET_KEY is required"),
            (
                vec![
                    ("XTT_GITHUB_CLIENT_ID", "a"),
                    ("XTT_GITHUB_CLIENT_SECRET", "b"),
                ],
                "XTT_SECRET_KEY is required",
            ),
            (
                vec![
                    ("XTT_GITHUB_CLIENT_ID", "a"),
                    ("XTT_GITHUB_CLIENT_SECRET", "b"),
                    ("XTT_SECRET_KEY", KEY),
                ],
                "XTT_AUTH_BASE_URL (or XTT_PUBLIC_ORIGIN) is required",
            ),
        ];
        for (vars, want) in cases {
            let e = format!("{:#}", load(&vars).unwrap_err());
            assert!(e.contains(want), "{vars:?}: {e:?} lacks {want:?}");
        }
    }
}
