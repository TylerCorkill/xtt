//! The OAuth / OpenID Connect sign-in flow, shared by every provider.
//!
//! * `GET /auth/{provider}/start?next=&intent=login|link` makes a fresh `state`, nonce and
//!   PKCE verifier, seals them (with `next`, the intent and, for a link, the session it
//!   came from) into the short-lived `xtt_oauth` cookie, and redirects to the provider.
//! * `GET|POST /auth/{provider}/callback` opens that cookie, checks `state`, exchanges the
//!   code (the provider half is in `providers.rs`), then signs in, signs up or links, and
//!   redirects to `next`. Failures redirect to `/login#error=<code>` (or
//!   `/account#error=<code>` for a link). Only Apple uses the POST form; it is exempt from
//!   the Origin CSRF check (`host::csrf_ok`) since Apple posts it cross-site, and is
//!   protected by `state` instead.
//! * `DELETE /api/me/identities/{provider}` unlinks, keeping at least one identity.

use super::crypto::{self, Sealer};
use super::db::{self, Link, SignIn, Unlink};
use super::providers::{self, FlowSecrets, Provider, ProviderIdentity};
use super::session::{self, MaybeUser, RequireUser};
use crate::AppState;
use crate::config::Config;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const FLOW_COOKIE: &str = "xtt_oauth";
/// How long a sign-in may take at the provider.
const FLOW_TTL: i64 = 600;
const MAX_NEXT_LEN: usize = 512;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/{provider}/start", get(start))
        .route(
            "/auth/{provider}/callback",
            get(callback_get).post(callback_post),
        )
        .route("/api/me/identities/{provider}", delete(unlink))
}

/// Where to go after signing in: `next` if it's a local board or invite path, or the
/// account page (where linking a provider starts), else `/`. Anything that could leave the
/// site (`//host`, `https://..`, backslashes) is refused.
pub fn safe_next(next: Option<&str>) -> &str {
    match next {
        Some(n) if is_local_next(n) => n,
        _ => "/",
    }
}

fn is_local_next(n: &str) -> bool {
    if n == "/account" || n == "/boards" {
        return true;
    }
    let Some(rest) = n.strip_prefix("/b/").or_else(|| n.strip_prefix("/i/")) else {
        return false;
    };
    !rest.is_empty()
        && n.len() <= MAX_NEXT_LEN
        && n.bytes().all(|b| b.is_ascii_graphic() && b != b'\\')
        && !n.contains("//")
        && !n.split(['/', '?', '#']).any(|seg| seg == "..")
}

/// What the flow cookie carries from `start` to `callback`.
#[derive(Serialize, Deserialize, Debug)]
struct Flow {
    provider: String,
    state: String,
    nonce: String,
    pkce: String,
    next: String,
    /// For `intent=link`: the base64url sha256 of the session that started it. The callback
    /// can't rely on the session cookie (Apple posts cross-site, so a `Lax` cookie isn't
    /// sent), so it checks this session is still live instead.
    link: Option<String>,
    exp: i64,
}

/// The flow cookie's sealer. `Config::validate` requires `XTT_SECRET_KEY` whenever a
/// provider is on, and these routes 404 for a provider that's off.
fn sealer(cfg: &Config) -> Sealer {
    let key = cfg
        .secret_key
        .as_ref()
        .expect("a provider is on, so XTT_SECRET_KEY is set");
    Sealer::new(key, "oauth-flow")
}

fn flow_cookie(cfg: &Config, p: Provider, value: &str, max_age: i64) -> HeaderValue {
    // Apple's callback is a cross-site POST: only a `SameSite=None` (hence `Secure`) cookie
    // comes back with it. The others return with a top-level GET, which `Lax` allows.
    let same_site = if p.form_post() {
        "None; Secure"
    } else if cfg.secure_cookies() || cfg.auth_base_url().is_some_and(|o| o.is_https()) {
        "Lax; Secure"
    } else {
        "Lax"
    };
    HeaderValue::from_str(&format!(
        "{FLOW_COOKIE}={value}; Path=/auth/; Max-Age={max_age}; HttpOnly; SameSite={same_site}"
    ))
    .expect("cookie header is ASCII")
}

fn cookie_values<'a>(headers: &'a HeaderMap, name: &'a str) -> impl Iterator<Item = &'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(move |(n, _)| *n == name)
        .map(|(_, v)| v.trim().trim_matches('"'))
}

fn internal(msg: &str, e: impl std::fmt::Display) -> Response {
    tracing::error!(error = %e, "{msg}");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

#[derive(Deserialize)]
struct StartQuery {
    next: Option<String>,
    intent: Option<String>,
}

async fn start(
    State(state): State<AppState>,
    Path(provider): Path<String>,
    Query(q): Query<StartQuery>,
    MaybeUser(user): MaybeUser,
) -> Response {
    let cfg = state.config();
    let Some(p) = Provider::parse(&provider).filter(|p| p.enabled(cfg)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let link = match q.intent.as_deref() {
        None | Some("login") => None,
        Some("link") => match user {
            Some(u) => Some(URL_SAFE_NO_PAD.encode(u.token_hash)),
            _ => return fail(true, "not_signed_in"),
        },
        Some(_) => return (StatusCode::BAD_REQUEST, "bad intent").into_response(),
    };
    let sealer = sealer(cfg);
    let secrets = FlowSecrets {
        state: crypto::random_token(32),
        nonce: crypto::random_token(32),
        // 43..128 chars of [A-Za-z0-9-._~] (RFC 7636); 32 bytes of base64url is 43.
        pkce_verifier: crypto::random_token(32),
    };
    let url = match providers::authorize_url(cfg, p, &secrets) {
        Ok(u) => u,
        Err(e) => return internal("oauth authorize url", e),
    };
    let flow = Flow {
        provider: p.name().into(),
        state: secrets.state,
        nonce: secrets.nonce,
        pkce: secrets.pkce_verifier,
        next: safe_next(q.next.as_deref()).into(),
        link,
        exp: session::now_secs() + FLOW_TTL,
    };
    let sealed = sealer.seal(
        FLOW_COOKIE.as_bytes(),
        &serde_json::to_vec(&flow).expect("flow serializes"),
    );
    let mut r = Redirect::to(&url).into_response();
    r.headers_mut()
        .append(header::SET_COOKIE, flow_cookie(cfg, p, &sealed, FLOW_TTL));
    r
}

#[derive(Deserialize, Default, Debug)]
struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    /// Apple, first sign-in only: the user's name and email as JSON.
    user: Option<String>,
}

async fn callback_get(
    State(state): State<AppState>,
    Path(provider): Path<String>,
    headers: HeaderMap,
    Query(params): Query<CallbackParams>,
) -> Response {
    callback(state, provider, headers, params, false).await
}

async fn callback_post(
    State(state): State<AppState>,
    Path(provider): Path<String>,
    headers: HeaderMap,
    Form(params): Form<CallbackParams>,
) -> Response {
    callback(state, provider, headers, params, true).await
}

/// Redirect for a failed flow.
fn fail(link: bool, code: &str) -> Response {
    let page = if link { "/account" } else { "/login" };
    Redirect::to(&format!("{page}#error={code}")).into_response()
}

async fn callback(
    state: AppState,
    provider: String,
    headers: HeaderMap,
    params: CallbackParams,
    posted: bool,
) -> Response {
    let cfg = state.config();
    let Some(p) = Provider::parse(&provider).filter(|p| p.enabled(cfg)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if posted != p.form_post() {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let mut r = finish(&state, p, &headers, params).await;
    // The flow is single-use whatever happened.
    r.headers_mut()
        .append(header::SET_COOKIE, flow_cookie(cfg, p, "", 0));
    r
}

async fn finish(
    state: &AppState,
    p: Provider,
    headers: &HeaderMap,
    params: CallbackParams,
) -> Response {
    let cfg = state.config();
    let sealer = sealer(cfg);
    let now = session::now_secs();
    let flow = cookie_values(headers, FLOW_COOKIE)
        .filter_map(|v| sealer.open(FLOW_COOKIE.as_bytes(), v))
        .filter_map(|b| serde_json::from_slice::<Flow>(&b).ok())
        .find(|f| f.provider == p.name() && f.exp > now);
    let Some(flow) = flow else {
        tracing::debug!(provider = p.name(), "callback without a live flow cookie");
        return fail(false, "bad_state");
    };
    let link = flow.link.is_some();
    if !params
        .state
        .as_deref()
        .is_some_and(|s| crypto::ct_eq(s.as_bytes(), flow.state.as_bytes()))
    {
        tracing::debug!(provider = p.name(), "oauth state mismatch");
        return fail(link, "bad_state");
    }
    if let Some(err) = params.error.as_deref() {
        tracing::debug!(provider = p.name(), error = err, "provider error");
        let code = match err {
            "access_denied" | "user_cancelled_authorize" => "denied",
            _ => "provider_error",
        };
        return fail(link, code);
    }
    let Some(code) = params.code else {
        return fail(link, "provider_error");
    };
    let mut id = match providers::exchange(cfg, p, code, flow.pkce, &flow.nonce).await {
        Ok(id) => id,
        Err(e) => {
            tracing::warn!(provider = p.name(), error = %e, "sign-in failed");
            return fail(link, "sign_in_failed");
        }
    };
    if id.name.is_none() && p == Provider::Apple {
        id.name = params.user.as_deref().and_then(providers::apple_user_name);
    }
    match flow.link {
        Some(hash) => link_to_session(state, p, &hash, &id, &flow.next, now).await,
        None => sign_in(state, p, headers, &id, &flow.next).await,
    }
}

async fn sign_in(
    state: &AppState,
    p: Provider,
    headers: &HeaderMap,
    id: &ProviderIdentity,
    next: &str,
) -> Response {
    let pool = state.store().pool();
    let display_name = id
        .name
        .as_deref()
        .and_then(providers::clean_name)
        .or_else(|| id.email.as_deref().and_then(providers::clean_name))
        .unwrap_or_else(|| format!("{} user", p.label()));
    let user_id = match db::sign_in_identity(
        pool,
        p.name(),
        &id.subject,
        &display_name,
        id.email.as_deref(),
        state.config().allow_signup,
        session::now_secs(),
    )
    .await
    {
        Ok(SignIn::Existing(uid) | SignIn::Created(uid)) => uid,
        Ok(SignIn::SignupClosed) => return fail(false, "signup_disabled"),
        Err(e) => return internal("oauth sign-in", e),
    };
    // Replace any session this browser already had (if its cookie came along).
    if let Err(e) = session::revoke(state, headers).await {
        return internal("oauth sign-in", e);
    }
    let mfa = match db::totp_enabled(pool, user_id).await {
        Ok(m) => m,
        Err(e) => return internal("oauth sign-in", e),
    };
    let cookie = match session::issue(state, user_id, mfa).await {
        Ok(c) => c,
        Err(e) => return internal("oauth sign-in", e),
    };
    // With TOTP on, this is only the first factor: the session stays `mfa_pending` until a
    // code is posted to `/auth/2fa` from `/login#2fa`, which then goes on to `next`.
    let to = if !mfa {
        next.to_string()
    } else if next == "/" {
        "/login#2fa".to_string()
    } else {
        format!("/login?next={}#2fa", encode_next(next))
    };
    let mut r = Redirect::to(&to).into_response();
    r.headers_mut().append(header::SET_COOKIE, cookie);
    r
}

/// Percent-encode a `safe_next` path for a query string (keeps unreserved chars and `/`).
fn encode_next(next: &str) -> String {
    let mut out = String::with_capacity(next.len());
    for b in next.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

async fn link_to_session(
    state: &AppState,
    p: Provider,
    session_hash: &str,
    id: &ProviderIdentity,
    next: &str,
    now: i64,
) -> Response {
    let pool = state.store().pool();
    // `session_hash` came sealed from `start`, so it decodes; an empty hash matches nothing.
    let hash = URL_SAFE_NO_PAD.decode(session_hash).unwrap_or_default();
    let user_id = match db::session(pool, &hash).await {
        Ok(Some(s)) if s.expires_at > now && !s.mfa_pending => s.user.id,
        Ok(_) => return fail(true, "not_signed_in"),
        Err(e) => return internal("oauth link", e),
    };
    match db::link_identity(pool, user_id, p.name(), &id.subject, id.email.as_deref()).await {
        Ok(Link::Linked | Link::AlreadyYours) => Redirect::to(next).into_response(),
        Ok(Link::OwnedByOther) => fail(true, "identity_in_use"),
        Ok(Link::ProviderTaken) => fail(true, "provider_already_linked"),
        Err(e) => internal("oauth link", e),
    }
}

/// `DELETE /api/me/identities/{provider}`: 204, 404 if not linked, 409 if it's the last.
async fn unlink(
    State(state): State<AppState>,
    RequireUser(s): RequireUser,
    Path(provider): Path<String>,
) -> Response {
    match db::unlink_identity(state.store().pool(), s.user.id, &provider).await {
        Ok(Unlink::Removed) => StatusCode::NO_CONTENT.into_response(),
        Ok(Unlink::NotLinked) => StatusCode::NOT_FOUND.into_response(),
        Ok(Unlink::LastIdentity) => (
            StatusCode::CONFLICT,
            Json(json!({ "error": "last_identity" })),
        )
            .into_response(),
        Err(e) => internal("unlink identity", e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_must_be_a_local_board_or_invite_path() {
        for ok in [
            "/b/abc",
            "/i/xyz",
            "/b/abc?x=1#y",
            "/b/a-b_c.d~",
            "/account",
            "/boards",
        ] {
            assert_eq!(safe_next(Some(ok)), ok, "{ok}");
        }
        for bad in [
            "",
            "/",
            "/b/",
            "/i/",
            "/b",
            "/login",
            "/account/x",
            "/account?x",
            "/boards/x",
            "/api/me",
            "b/abc",
            "//evil.example",
            "/b//evil.example",
            "https://evil.example/b/abc",
            "/\\evil.example",
            "/b/abc\\..",
            "/b/../../x",
            "/b/a/..",
            "/b/a b",
            "/b/a\r\nSet-Cookie: x=1",
            "/b/é",
            "javascript:alert(1)",
        ] {
            assert_eq!(safe_next(Some(bad)), "/", "{bad:?}");
        }
        assert_eq!(safe_next(None), "/");
        assert_eq!(safe_next(Some(&format!("/b/{}", "a".repeat(600)))), "/");
    }

    #[test]
    fn next_is_encoded_for_the_2fa_redirect() {
        assert_eq!(encode_next("/b/abc"), "/b/abc");
        assert_eq!(encode_next("/b/a?x=1#y"), "/b/a%3Fx%3D1%23y");
    }

    #[test]
    fn flow_cookie_attributes() {
        let cfg = Config::default();
        let g = flow_cookie(&cfg, Provider::Google, "v", FLOW_TTL);
        let g = g.to_str().unwrap();
        assert!(g.starts_with("xtt_oauth=v; Path=/auth/; Max-Age=600; HttpOnly"));
        assert!(g.ends_with("SameSite=Lax"));
        let a = flow_cookie(&cfg, Provider::Apple, "v", FLOW_TTL);
        assert!(a.to_str().unwrap().ends_with("SameSite=None; Secure"));
        let https = Config {
            auth_base_url: Some(crate::host::PublicOrigin::parse("https://xtt.me").unwrap()),
            ..Default::default()
        };
        let g = flow_cookie(&https, Provider::Github, "v", FLOW_TTL);
        assert!(g.to_str().unwrap().ends_with("SameSite=Lax; Secure"));
    }
}
