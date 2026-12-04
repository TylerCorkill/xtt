//! Cookie sessions.
//!
//! The `xtt_session` cookie holds 32 random bytes (base64url); the DB stores only their
//! sha256, so a leaked database can't be replayed as cookies. Sessions last `TTL` from the
//! last activity: each request that finds `last_seen` at least `TOUCH_EVERY` old moves
//! `last_seen` and `expires_at` forward. The DB is authoritative for expiry, so the cookie
//! itself is given a long `Max-Age` and never needs re-sending to slide.
//!
//! A session issued to a user with TOTP on starts `mfa_pending`: it lasts `PENDING_TTL`,
//! doesn't slide, and counts as signed out everywhere except `POST /auth/2fa`, which swaps
//! it for a full session (`upgrade`).

use super::db::{self, User};
use crate::AppState;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

pub const COOKIE: &str = "xtt_session";
/// Sliding session lifetime: 30 days.
pub const TTL: i64 = 30 * 24 * 3600;
/// An `mfa_pending` session's lifetime: time to fetch the phone, not to come back tomorrow.
pub const PENDING_TTL: i64 = 10 * 60;
/// `last_seen` is written at most this often per session.
pub const TOUCH_EVERY: i64 = 60;
/// Browsers cap cookie lifetimes at 400 days; the DB expiry is what actually applies.
const COOKIE_MAX_AGE: i64 = 400 * 24 * 3600;

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Clone, PartialEq, Eq)]
pub struct Token([u8; 32]);

impl Token {
    pub fn generate() -> Self {
        let mut b = [0u8; 32];
        getrandom::fill(&mut b).expect("OS random source unavailable");
        Self(b)
    }

    pub fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.0).into()
    }

    pub fn encode(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    pub fn decode(s: &str) -> Option<Self> {
        URL_SAFE_NO_PAD.decode(s).ok()?.try_into().ok().map(Self)
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(..)")
    }
}

/// The session token from the request's `Cookie` header(s): the first well-formed
/// `xtt_session` value.
pub fn token_from_headers(headers: &HeaderMap) -> Option<Token> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(name, _)| *name == COOKIE)
        .find_map(|(_, value)| Token::decode(value.trim().trim_matches('"')))
}

fn cookie(value: &str, max_age: i64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}={value}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}"
    ))
    .expect("cookie header is ASCII")
}

pub fn set_cookie(token: &Token, secure: bool) -> HeaderValue {
    cookie(&token.encode(), COOKIE_MAX_AGE, secure)
}

pub fn clear_cookie(secure: bool) -> HeaderValue {
    cookie("", 0, secure)
}

/// What a stored session means at `now`.
#[derive(Debug, PartialEq, Eq)]
pub enum Liveness {
    Expired,
    /// `touch`: write `last_seen = now`, `expires_at = now + TTL`.
    Live {
        touch: bool,
    },
}

pub fn liveness(expires_at: i64, last_seen: i64, now: i64) -> Liveness {
    if now >= expires_at {
        Liveness::Expired
    } else {
        Liveness::Live {
            touch: now - last_seen >= TOUCH_EVERY,
        }
    }
}

/// A signed-in user, as found from the request's session cookie.
#[derive(Clone, Debug)]
pub struct SessionUser {
    pub user: User,
    /// Signed in with the first factor only; TOTP still to be entered.
    pub mfa_pending: bool,
    pub token_hash: [u8; 32],
}

/// Create a session for `user_id`; returns the `Set-Cookie` value to send.
pub async fn issue(state: &AppState, user_id: i64, mfa_pending: bool) -> sqlx::Result<HeaderValue> {
    let pool = state.store().pool();
    let now = now_secs();
    let token = Token::generate();
    let ttl = if mfa_pending { PENDING_TTL } else { TTL };
    db::insert_session(pool, &token.hash(), user_id, mfa_pending, now, now + ttl).await?;
    if let Err(e) = db::delete_expired_sessions(pool, now).await {
        tracing::warn!(error = %e, "expired session cleanup failed");
    }
    Ok(set_cookie(&token, state.config().secure_cookies()))
}

/// Replace a pending session with a full one (a new token, so whoever saw the pending
/// cookie doesn't get the signed-in one); returns the `Set-Cookie` value.
pub async fn upgrade(state: &AppState, pending: &SessionUser) -> sqlx::Result<HeaderValue> {
    db::delete_session(state.store().pool(), &pending.token_hash).await?;
    issue(state, pending.user.id, false).await
}

/// Delete the request's session, if it has one.
pub async fn revoke(state: &AppState, headers: &HeaderMap) -> sqlx::Result<()> {
    match token_from_headers(headers) {
        Some(t) => db::delete_session(state.store().pool(), &t.hash()).await,
        None => Ok(()),
    }
}

/// The request's live session, sliding its expiry when due.
pub async fn current(state: &AppState, headers: &HeaderMap) -> sqlx::Result<Option<SessionUser>> {
    let Some(token) = token_from_headers(headers) else {
        return Ok(None);
    };
    let pool = state.store().pool();
    let hash = token.hash();
    let Some(row) = db::session(pool, &hash).await? else {
        return Ok(None);
    };
    let now = now_secs();
    match liveness(row.expires_at, row.last_seen, now) {
        Liveness::Expired => {
            db::delete_session(pool, &hash).await?;
            return Ok(None);
        }
        Liveness::Live { touch: true } if !row.mfa_pending => {
            db::touch_session(pool, &hash, now, now + TTL).await?
        }
        Liveness::Live { .. } => {}
    }
    Ok(Some(SessionUser {
        user: row.user,
        mfa_pending: row.mfa_pending,
        token_hash: hash,
    }))
}

fn db_error(e: sqlx::Error) -> Response {
    tracing::error!(error = %e, "session lookup failed");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// The fully signed-in user, if any. A session still waiting on TOTP counts as signed out.
pub struct MaybeUser(pub Option<SessionUser>);

impl FromRequestParts<AppState> for MaybeUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        current(state, &parts.headers)
            .await
            .map(|s| MaybeUser(s.filter(|s| !s.mfa_pending)))
            .map_err(db_error)
    }
}

/// A fully signed-in user; 401 otherwise (no session, or TOTP still pending).
pub struct RequireUser(pub SessionUser);

impl FromRequestParts<AppState> for RequireUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        match current(state, &parts.headers).await.map_err(db_error)? {
            Some(s) if !s.mfa_pending => Ok(RequireUser(s)),
            _ => Err(StatusCode::UNAUTHORIZED.into_response()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_stay_out_of_debug_output() {
        let t = Token::generate();
        assert_eq!(format!("{t:?}"), "Token(..)");
        assert!(!format!("{t:?}").contains(&t.encode()));
    }

    fn headers(cookies: &[&str]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for c in cookies {
            h.append(header::COOKIE, c.parse().unwrap());
        }
        h
    }

    #[test]
    fn token_round_trips_and_hash_is_stable() {
        let t = Token::generate();
        assert_eq!(t.encode().len(), 43);
        assert_eq!(Token::decode(&t.encode()), Some(t.clone()));
        assert_eq!(t.hash(), t.hash());
        assert_ne!(Token::generate(), t);
        assert_eq!(Token::decode("short"), None);
        assert_eq!(Token::decode(&"A".repeat(44)), None);
        assert_eq!(Token::decode("!!!"), None);
    }

    #[test]
    fn cookie_parsing_finds_the_session_among_others() {
        let t = Token::generate();
        let v = t.encode();
        assert_eq!(token_from_headers(&headers(&[])), None);
        assert_eq!(
            token_from_headers(&headers(&[&format!("a=1; {COOKIE}={v}; b=2")])),
            Some(t.clone())
        );
        assert_eq!(
            token_from_headers(&headers(&["a=1", &format!("{COOKIE}={v}")])),
            Some(t.clone())
        );
        assert_eq!(
            token_from_headers(&headers(&[&format!("{COOKIE}=\"{v}\"")])),
            Some(t.clone())
        );
        // A malformed duplicate doesn't hide a good one.
        assert_eq!(
            token_from_headers(&headers(&[&format!("{COOKIE}=junk; {COOKIE}={v}")])),
            Some(t.clone())
        );
        // Name must match exactly.
        assert_eq!(
            token_from_headers(&headers(&[&format!("x{COOKIE}={v}; {COOKIE}x={v}")])),
            None
        );
        assert_eq!(token_from_headers(&headers(&[&format!("{COOKIE}=")])), None);
    }

    #[test]
    fn set_cookie_attributes() {
        let t = Token::generate();
        let plain = set_cookie(&t, false);
        let plain = plain.to_str().unwrap();
        assert!(plain.starts_with(&format!("{COOKIE}={}; ", t.encode())));
        assert!(plain.contains("HttpOnly"));
        assert!(plain.contains("SameSite=Lax"));
        assert!(plain.contains("Path=/"));
        assert!(!plain.contains("Secure"));
        assert!(set_cookie(&t, true).to_str().unwrap().ends_with("; Secure"));
        let cleared = clear_cookie(false);
        assert!(cleared.to_str().unwrap().contains("Max-Age=0"));
    }

    #[test]
    fn expiry_and_sliding() {
        let created = 1_000_000;
        let exp = created + TTL;
        assert_eq!(
            liveness(exp, created, created),
            Liveness::Live { touch: false }
        );
        assert_eq!(
            liveness(exp, created, created + TOUCH_EVERY - 1),
            Liveness::Live { touch: false }
        );
        assert_eq!(
            liveness(exp, created, created + TOUCH_EVERY),
            Liveness::Live { touch: true }
        );
        assert_eq!(
            liveness(exp, created, exp - 1),
            Liveness::Live { touch: true }
        );
        assert_eq!(liveness(exp, created, exp), Liveness::Expired);
        assert_eq!(liveness(exp, created, exp + 1), Liveness::Expired);
    }

    #[tokio::test]
    async fn current_slides_and_expires() {
        let dir = tempfile::tempdir().unwrap();
        let (_router, state) = crate::build_app(crate::Config {
            db_path: dir.path().join("t.db"),
            ..Default::default()
        })
        .await
        .unwrap();
        let pool = state.store().pool().clone();
        db::sign_in_identity(&pool, "dev", "ann", "Ann", None, true, 0)
            .await
            .unwrap();
        let uid = db::test_uid(&pool, "dev", "ann").await;
        let token = Token::generate();
        let hash = token.hash();
        let h = headers(&[&format!("{COOKIE}={}", token.encode())]);
        let now = now_secs();

        // Seen 2 minutes ago, 1 hour left: live, and both times move forward.
        db::insert_session(&pool, &hash, uid, false, now - 120, now + 3600)
            .await
            .unwrap();
        let s = current(&state, &h).await.unwrap().unwrap();
        assert_eq!(s.user.display_name, "Ann");
        let row = db::session(&pool, &hash).await.unwrap().unwrap();
        assert!(row.last_seen >= now);
        assert!(row.expires_at >= now + TTL);

        // Expired: not returned, and the row is gone.
        db::touch_session(&pool, &hash, now - 10, now - 1)
            .await
            .unwrap();
        assert!(current(&state, &h).await.unwrap().is_none());
        assert!(db::session(&pool, &hash).await.unwrap().is_none());
        state.shutdown().await;
    }
}
