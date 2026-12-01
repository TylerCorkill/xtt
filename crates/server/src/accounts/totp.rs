//! TOTP two-factor authentication (RFC 6238: SHA1, 6 digits, 30 s steps, ±1 step).
//!
//! * `POST /api/me/totp/setup` stores a new secret, not yet enabled, and returns its
//!   `otpauth://` URI and a QR code (SVG).
//! * `POST /api/me/totp/enable {code}` checks a code against it, turns TOTP on and returns
//!   the recovery codes. They're shown only this once.
//! * `POST /api/me/totp/disable {code}` takes a TOTP or recovery code.
//! * `POST /auth/2fa {code}` swaps an `mfa_pending` session for a full one, given a TOTP
//!   code or an unused recovery code.
//!
//! Secrets are sealed with `XTT_SECRET_KEY` (bound to the user id). The last accepted time
//! step is stored, so a code can't be replayed, even within its window. Recovery codes are
//! 80 random bits each and stored as sha256. Wrong codes on `/auth/2fa` and `disable` count
//! against the session; `MAX_FAILURES` of them revoke it.

use super::crypto::{self, Sealer};
use super::db;
use super::session::{self, RequireUser, SessionUser};
use crate::AppState;
use crate::config::Config;
use crate::ratelimit::KeyedLimiter;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use totp_rs::{Algorithm, Builder, Totp};

pub const ISSUER: &str = "xtt";
const DIGITS: usize = 6;
const STEP_SECS: u64 = 30;
/// Steps either side of now that are accepted (clock drift, slow typing).
const SKEW: u64 = 1;
/// 160 bits, as RFC 4226 recommends.
const SECRET_LEN: usize = 20;
pub const RECOVERY_CODES: usize = 10;
/// Characters per recovery code: 16 × 5 bits = 80 bits.
const RECOVERY_LEN: usize = 16;
/// Crockford base32: no i, l, o or u, so codes read back unambiguously.
const RECOVERY_ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
/// Wrong codes a session may enter before it's revoked.
pub const MAX_FAILURES: f64 = 5.0;
/// One more attempt is allowed back every this many seconds.
const FAILURE_REFILL_SECS: f64 = 600.0;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/me/totp/setup", post(setup))
        .route("/api/me/totp/enable", post(enable))
        .route("/api/me/totp/disable", post(disable))
        .route("/auth/2fa", post(second_factor))
}

/// Wrong-code counts, keyed by session token hash.
pub fn failure_limiter() -> KeyedLimiter<[u8; 32]> {
    KeyedLimiter::new(1.0 / FAILURE_REFILL_SECS, MAX_FAILURES)
}

// ---- Pure helpers -------------------------------------------------------------------

pub fn new_secret() -> [u8; SECRET_LEN] {
    let mut s = [0u8; SECRET_LEN];
    getrandom::fill(&mut s).expect("OS random source unavailable");
    s
}

fn totp(secret: &[u8], account: &str) -> Totp {
    Builder::new()
        .with_algorithm(Algorithm::SHA1)
        .with_digits(DIGITS as u8)
        .with_skew(SKEW as u16)
        .with_step_duration(STEP_SECS)
        .with_secret(secret.to_vec())
        .with_issuer(Some(ISSUER))
        .with_account_name(account)
        .build_noncompliant()
}

/// The label an authenticator app shows under the issuer: no `:`, which separates the two.
fn account_label(user: &db::User) -> String {
    let label = user.email.as_deref().unwrap_or(&user.display_name);
    let label: String = label.chars().filter(|&c| c != ':').collect();
    if label.trim().is_empty() {
        format!("user {}", user.id)
    } else {
        label
    }
}

pub fn otpauth_uri(secret: &[u8], account: &str) -> String {
    totp(secret, account)
        .to_url()
        .expect("account label has no ':' and isn't empty")
}

pub fn qr_svg(data: &str) -> String {
    qrcode::QrCode::new(data.as_bytes())
        .expect("an otpauth URI fits in a QR code")
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(200, 200)
        .build()
}

/// The code for time step `step`.
pub fn code_at(secret: &[u8], step: u64) -> String {
    totp(secret, "").generate(step * STEP_SECS).to_string()
}

/// The step `code` is valid for at unix time `now`, if it's within ±`SKEW` steps and
/// later than `last_step` (so an accepted code, or an older one, can't be used again).
pub fn verify(secret: &[u8], code: &str, now: u64, last_step: i64) -> Option<u64> {
    if code.len() != DIGITS || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let cur = now / STEP_SECS;
    (cur.saturating_sub(SKEW)..=cur + SKEW)
        .filter(|&s| i64::try_from(s).is_ok_and(|s| s > last_step))
        .find(|&s| crypto::ct_eq(code_at(secret, s).as_bytes(), code.as_bytes()))
}

/// What a submitted code looks like.
#[derive(Debug, PartialEq, Eq)]
pub enum Code {
    Totp(String),
    /// sha256 of the normalized recovery code.
    Recovery([u8; 32]),
}

/// Six digits (spaces allowed) are a TOTP code; anything else is tried as a recovery code.
pub fn parse_code(input: &str) -> Option<Code> {
    let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() == DIGITS && compact.bytes().all(|b| b.is_ascii_digit()) {
        return Some(Code::Totp(compact));
    }
    normalize_recovery(&compact).map(|c| Code::Recovery(hash_recovery(&c)))
}

/// Lowercase, without separators, with the letters Crockford base32 leaves out read as
/// the digits they look like. `None` if it can't be a recovery code.
fn normalize_recovery(input: &str) -> Option<String> {
    let out: String = input
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\t'))
        .map(|c| match c.to_ascii_lowercase() {
            'o' => '0',
            'i' | 'l' => '1',
            c => c,
        })
        .collect();
    (out.len() == RECOVERY_LEN && out.bytes().all(|b| RECOVERY_ALPHABET.contains(&b)))
        .then_some(out)
}

pub fn hash_recovery(normalized: &str) -> [u8; 32] {
    Sha256::digest(normalized.as_bytes()).into()
}

/// Fresh recovery codes, formatted `xxxx-xxxx-xxxx-xxxx`.
pub fn generate_recovery_codes() -> Vec<String> {
    (0..RECOVERY_CODES)
        .map(|_| {
            let mut b = [0u8; RECOVERY_LEN];
            getrandom::fill(&mut b).expect("OS random source unavailable");
            // 256 is a multiple of 32, so masking is unbiased.
            let chars: Vec<char> = b
                .iter()
                .map(|x| RECOVERY_ALPHABET[(x & 31) as usize] as char)
                .collect();
            chars
                .chunks(4)
                .map(|c| c.iter().collect::<String>())
                .collect::<Vec<_>>()
                .join("-")
        })
        .collect()
}

fn sealer(cfg: &Config) -> Option<Sealer> {
    cfg.secret_key
        .as_ref()
        .map(|k| Sealer::new(k, "totp-secret"))
}

/// Binds a sealed secret to its user, so rows can't be swapped between users.
fn aad(user_id: i64) -> Vec<u8> {
    format!("totp:{user_id}").into_bytes()
}

// ---- Routes -------------------------------------------------------------------------

fn error(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({ "error": code }))).into_response()
}

fn internal(msg: &str, e: impl std::fmt::Display) -> Response {
    tracing::error!(error = %e, "{msg}");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// A server-side failure, already logged; answers 500.
struct Failed;

impl IntoResponse for Failed {
    fn into_response(self) -> Response {
        StatusCode::INTERNAL_SERVER_ERROR.into_response()
    }
}

fn failed(msg: &str, e: impl std::fmt::Display) -> Failed {
    tracing::error!(error = %e, "{msg}");
    Failed
}

#[derive(Deserialize)]
struct CodeBody {
    code: String,
}

/// The user's decrypted secret, with the row.
fn open_secret(state: &AppState, user_id: i64, row: &db::TotpRow) -> Result<Vec<u8>, Failed> {
    let Some(sealer) = sealer(state.config()) else {
        return Err(failed("totp", "no XTT_SECRET_KEY"));
    };
    sealer
        .open_raw(&aad(user_id), &row.secret_enc)
        .ok_or_else(|| {
            failed(
                "totp",
                "stored secret doesn't open (XTT_SECRET_KEY changed?)",
            )
        })
}

enum Verdict {
    Accepted,
    Rejected,
    NotEnabled,
}

/// Check a TOTP code (and, when `recovery`, a recovery code) against the user's enabled
/// TOTP, consuming the step or the recovery code on success.
async fn check(
    state: &AppState,
    user_id: i64,
    input: &str,
    recovery: bool,
) -> Result<Verdict, Failed> {
    let pool = state.store().pool();
    let row = match db::totp(pool, user_id).await {
        Ok(Some(r)) if r.enabled => r,
        Ok(_) => return Ok(Verdict::NotEnabled),
        Err(e) => return Err(failed("totp", e)),
    };
    let ok = match parse_code(input) {
        Some(Code::Totp(code)) => {
            let secret = open_secret(state, user_id, &row)?;
            match verify(&secret, &code, session::now_secs() as u64, row.last_step) {
                Some(step) => db::claim_totp_step(pool, user_id, step as i64)
                    .await
                    .map_err(|e| failed("totp", e))?,
                None => false,
            }
        }
        Some(Code::Recovery(hash)) if recovery => {
            db::use_recovery_code(pool, user_id, &hash, session::now_secs())
                .await
                .map_err(|e| failed("totp", e))?
        }
        _ => false,
    };
    Ok(if ok {
        Verdict::Accepted
    } else {
        Verdict::Rejected
    })
}

/// A wrong code on `s`: 403 `invalid_code`, or, once the session has used up its attempts,
/// revoke it and answer 401 `locked_out` with the cookie cleared.
async fn wrong_code(state: &AppState, s: &SessionUser) -> Response {
    if !state.mfa_failures().fail(&s.token_hash) {
        return error(StatusCode::FORBIDDEN, "invalid_code");
    }
    tracing::warn!(
        user_id = s.user.id,
        "too many wrong TOTP codes; session revoked"
    );
    if let Err(e) = db::delete_session(state.store().pool(), &s.token_hash).await {
        return internal("totp lockout", e);
    }
    let mut r = error(StatusCode::UNAUTHORIZED, "locked_out");
    r.headers_mut().append(
        header::SET_COOKIE,
        session::clear_cookie(state.config().secure_cookies()),
    );
    r
}

/// `POST /api/me/totp/setup` → `{otpauth_uri, secret, qr_svg}`. 409 `totp_enabled` if it's
/// already on; calling it again before enabling replaces the secret.
async fn setup(State(state): State<AppState>, RequireUser(s): RequireUser) -> Response {
    let Some(sealer) = sealer(state.config()) else {
        return internal("totp setup", "no XTT_SECRET_KEY");
    };
    let secret = new_secret();
    let sealed = sealer.seal_raw(&aad(s.user.id), &secret);
    match db::set_pending_totp(state.store().pool(), s.user.id, &sealed).await {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::CONFLICT, "totp_enabled"),
        Err(e) => return internal("totp setup", e),
    }
    let uri = otpauth_uri(&secret, &account_label(&s.user));
    Json(json!({
        "otpauth_uri": uri,
        // For typing into an app by hand.
        "secret": totp(&secret, "").secret().to_base32(),
        "qr_svg": qr_svg(&uri),
    }))
    .into_response()
}

/// `POST /api/me/totp/enable {code}` → `{recovery_codes}`. 409 `setup_required` without a
/// setup, `totp_enabled` if already on; 403 `invalid_code`.
async fn enable(
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
    Json(body): Json<CodeBody>,
) -> Response {
    let pool = state.store().pool();
    let row = match db::totp(pool, s.user.id).await {
        Ok(Some(r)) if !r.enabled => r,
        Ok(Some(_)) => return error(StatusCode::CONFLICT, "totp_enabled"),
        Ok(None) => return error(StatusCode::CONFLICT, "setup_required"),
        Err(e) => return internal("totp enable", e),
    };
    let secret = match open_secret(&state, s.user.id, &row) {
        Ok(s) => s,
        Err(f) => return f.into_response(),
    };
    let Some(Code::Totp(code)) = parse_code(&body.code) else {
        return error(StatusCode::FORBIDDEN, "invalid_code");
    };
    let Some(step) = verify(&secret, &code, session::now_secs() as u64, row.last_step) else {
        return error(StatusCode::FORBIDDEN, "invalid_code");
    };
    let codes = generate_recovery_codes();
    let hashes: Vec<[u8; 32]> = codes
        .iter()
        .map(|c| hash_recovery(&normalize_recovery(c).expect("generated codes are valid")))
        .collect();
    match db::enable_totp(pool, s.user.id, step as i64, &hashes).await {
        Ok(true) => Json(json!({ "recovery_codes": codes })).into_response(),
        // A concurrent enable (or setup) got there first.
        Ok(false) => error(StatusCode::CONFLICT, "totp_enabled"),
        Err(e) => internal("totp enable", e),
    }
}

/// `POST /api/me/totp/disable {code}` (TOTP or recovery code) → 204. 409
/// `totp_not_enabled`; 403 `invalid_code`; 401 `locked_out` after too many wrong codes.
async fn disable(
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
    Json(body): Json<CodeBody>,
) -> Response {
    match check(&state, s.user.id, &body.code, true).await {
        Ok(Verdict::Accepted) => {}
        Ok(Verdict::Rejected) => return wrong_code(&state, &s).await,
        Ok(Verdict::NotEnabled) => return error(StatusCode::CONFLICT, "totp_not_enabled"),
        Err(f) => return f.into_response(),
    }
    state.mfa_failures().clear(&s.token_hash);
    match db::disable_totp(state.store().pool(), s.user.id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal("totp disable", e),
    }
}

/// `POST /auth/2fa {code}` (TOTP or unused recovery code) → 204 with a new, full session
/// cookie. 401 `not_signed_in` without a pending session; 409 `not_pending` if already
/// fully signed in; 403 `invalid_code`; 401 `locked_out` after too many wrong codes.
async fn second_factor(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CodeBody>,
) -> Response {
    let s = match session::current(&state, &headers).await {
        Ok(Some(s)) if s.mfa_pending => s,
        Ok(Some(_)) => return error(StatusCode::CONFLICT, "not_pending"),
        Ok(None) => return error(StatusCode::UNAUTHORIZED, "not_signed_in"),
        Err(e) => return internal("2fa", e),
    };
    match check(&state, s.user.id, &body.code, true).await {
        Ok(Verdict::Accepted) => {}
        Ok(Verdict::Rejected) => return wrong_code(&state, &s).await,
        // TOTP was turned off since the first factor; start over rather than guess.
        Ok(Verdict::NotEnabled) => {
            if let Err(e) = db::delete_session(state.store().pool(), &s.token_hash).await {
                return internal("2fa", e);
            }
            return error(StatusCode::UNAUTHORIZED, "not_signed_in");
        }
        Err(f) => return f.into_response(),
    }
    state.mfa_failures().clear(&s.token_hash);
    match session::upgrade(&state, &s).await {
        Ok(cookie) => (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response(),
        Err(e) => internal("2fa", e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &[u8] = b"12345678901234567890";

    #[test]
    fn rfc6238_vectors() {
        // RFC 6238 Appendix B, SHA1, last 6 of the 8 digits.
        assert_eq!(code_at(SECRET, 59 / 30), "287082");
        assert_eq!(code_at(SECRET, 1111111109 / 30), "081804");
        assert_eq!(code_at(SECRET, 1234567890 / 30), "005924");
    }

    #[test]
    fn code_window_is_plus_minus_one_step() {
        let now = 1_000_000_000u64;
        let cur = now / 30;
        for (step, ok) in [
            (cur - 2, false),
            (cur - 1, true),
            (cur, true),
            (cur + 1, true),
            (cur + 2, false),
        ] {
            let code = code_at(SECRET, step);
            assert_eq!(
                verify(SECRET, &code, now, 0) == Some(step),
                ok,
                "step {step}"
            );
        }
        assert_eq!(verify(SECRET, "12345", now, 0), None);
        assert_eq!(verify(SECRET, "abcdef", now, 0), None);
        assert_eq!(
            verify(b"another secret 12345", &code_at(SECRET, cur), now, 0),
            None
        );
    }

    #[test]
    fn a_used_step_and_older_ones_are_refused() {
        let now = 1_000_000_000u64;
        let cur = now / 30;
        let code = code_at(SECRET, cur);
        let step = verify(SECRET, &code, now, 0).unwrap();
        // Replaying the same code once its step is recorded.
        assert_eq!(verify(SECRET, &code, now, step as i64), None);
        assert_eq!(verify(SECRET, &code, now + 15, step as i64), None);
        // An older code from the window, after a newer one was used.
        assert_eq!(
            verify(SECRET, &code_at(SECRET, cur - 1), now, step as i64),
            None
        );
        // The next step is still fine.
        assert_eq!(
            verify(SECRET, &code_at(SECRET, cur + 1), now, step as i64),
            Some(cur + 1)
        );
    }

    #[test]
    fn parsing_codes() {
        assert_eq!(parse_code(" 123 456 "), Some(Code::Totp("123456".into())));
        let codes = generate_recovery_codes();
        assert_eq!(codes.len(), RECOVERY_CODES);
        let c = &codes[0];
        assert_eq!(c.len(), 19);
        assert_eq!(c.matches('-').count(), 3);
        let h = hash_recovery(&c.replace('-', ""));
        assert_eq!(parse_code(c), Some(Code::Recovery(h)));
        assert_eq!(parse_code(&c.to_uppercase()), Some(Code::Recovery(h)));
        assert_eq!(parse_code(&c.replace('-', " ")), Some(Code::Recovery(h)));
        // Look-alikes read as digits.
        assert_eq!(
            parse_code("oil0-0000-0000-0000"),
            Some(Code::Recovery(hash_recovery("0110000000000000")))
        );
        assert_eq!(parse_code("short"), None);
        assert_eq!(parse_code("uuuu-uuuu-uuuu-uuuu"), None);
        assert_eq!(parse_code(""), None);
        let unique: std::collections::HashSet<_> = codes.iter().collect();
        assert_eq!(unique.len(), RECOVERY_CODES);
    }

    #[test]
    fn uri_and_qr() {
        let user = db::User {
            id: 3,
            display_name: "Ann: the first".into(),
            email: None,
        };
        let uri = otpauth_uri(SECRET, &account_label(&user));
        assert!(
            uri.starts_with("otpauth://totp/xtt:Ann%20the%20first?"),
            "{uri}"
        );
        assert!(uri.contains("secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"));
        assert!(uri.contains("issuer=xtt"));
        let svg = qr_svg(&uri);
        assert!(svg.contains("<svg"));
        let anon = db::User {
            id: 4,
            display_name: ":".into(),
            email: None,
        };
        assert_eq!(account_label(&anon), "user 4");
    }

    #[tokio::test]
    async fn recovery_codes_are_single_use_and_steps_are_claimed_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::Store::open(&dir.path().join("t.db"))
            .await
            .unwrap();
        let pool = store.pool();
        let db::SignIn::Created(uid) =
            db::sign_in_identity(pool, "dev", "ann", "Ann", None, true, 0)
                .await
                .unwrap()
        else {
            panic!()
        };
        assert!(!db::totp_enabled(pool, uid).await.unwrap());
        assert!(db::set_pending_totp(pool, uid, b"sealed").await.unwrap());
        // Not enabled yet: steps can't be claimed and sign-in doesn't need it.
        assert!(!db::claim_totp_step(pool, uid, 5).await.unwrap());
        assert!(!db::totp_enabled(pool, uid).await.unwrap());

        let codes = generate_recovery_codes();
        let hashes: Vec<_> = codes
            .iter()
            .map(|c| hash_recovery(&normalize_recovery(c).unwrap()))
            .collect();
        assert!(db::enable_totp(pool, uid, 10, &hashes).await.unwrap());
        assert!(db::totp_enabled(pool, uid).await.unwrap());
        // Enabled: setup can't replace the secret, enabling again is refused.
        assert!(!db::set_pending_totp(pool, uid, b"other").await.unwrap());
        assert!(!db::enable_totp(pool, uid, 11, &hashes).await.unwrap());

        assert!(!db::claim_totp_step(pool, uid, 10).await.unwrap());
        assert!(db::claim_totp_step(pool, uid, 11).await.unwrap());
        assert!(!db::claim_totp_step(pool, uid, 11).await.unwrap());

        assert!(
            db::use_recovery_code(pool, uid, &hashes[0], 1)
                .await
                .unwrap()
        );
        assert!(
            !db::use_recovery_code(pool, uid, &hashes[0], 2)
                .await
                .unwrap()
        );
        assert!(
            db::use_recovery_code(pool, uid, &hashes[1], 3)
                .await
                .unwrap()
        );
        assert!(
            !db::use_recovery_code(pool, uid + 1, &hashes[2], 3)
                .await
                .unwrap()
        );

        db::disable_totp(pool, uid).await.unwrap();
        assert!(db::totp(pool, uid).await.unwrap().is_none());
        assert!(
            !db::use_recovery_code(pool, uid, &hashes[2], 4)
                .await
                .unwrap()
        );
        store.close().await;
    }
}
