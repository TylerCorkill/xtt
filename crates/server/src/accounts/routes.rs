//! Account HTTP routes. Writes are CSRF-checked by `host::enforce` (matching `Origin`).

use super::db::{self, SignIn};
use super::session::{self, RequireUser};
use crate::AppState;
use crate::config::Config;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn router(config: &Config) -> Router<AppState> {
    let mut r = Router::new()
        .route("/api/me", get(me))
        .route("/api/auth/config", get(auth_config))
        .route("/auth/logout", post(logout))
        .merge(super::oauth::router())
        .merge(super::totp::router())
        .merge(super::boards::router());
    if config.dev_login {
        r = r.route("/auth/dev", post(dev_login));
    }
    r
}

fn internal(e: sqlx::Error) -> Response {
    tracing::error!(error = %e, "account query failed");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// `GET /api/me`: the signed-in user, linked and enabled providers, TOTP state. 401 if
/// not signed in.
async fn me(State(state): State<AppState>, RequireUser(s): RequireUser) -> Response {
    let pool = state.store().pool();
    let providers = match db::identities(pool, s.user.id).await {
        Ok(p) => p,
        Err(e) => return internal(e),
    };
    let totp = match db::totp_enabled(pool, s.user.id).await {
        Ok(t) => t,
        Err(e) => return internal(e),
    };
    let cfg = state.config();
    Json(json!({
        "user": s.user,
        "providers": providers,
        "enabled_providers": cfg.enabled_providers(),
        "allow_signup": cfg.allow_signup,
        "totp": totp,
    }))
    .into_response()
}

/// `GET /api/auth/config`: what the sign-in UI should offer, for signed-out visitors too.
async fn auth_config(State(state): State<AppState>) -> Json<Value> {
    let cfg = state.config();
    Json(json!({
        "enabled_providers": cfg.enabled_providers(),
        "allow_signup": cfg.allow_signup,
    }))
}

/// `POST /auth/logout`: delete the session and clear the cookie. Always 204.
async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(e) = session::revoke(&state, &headers).await {
        return internal(e);
    }
    (
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            session::clear_cookie(state.config().secure_cookies()),
        )],
    )
        .into_response()
}

#[derive(Deserialize)]
struct DevLogin {
    name: String,
}

const MAX_NAME_CHARS: usize = 64;

/// `POST /auth/dev {name}` (only with `XTT_DEV_LOGIN`): sign in as `name`, creating the
/// user on first use unless account creation is disabled. 204 when signed in; 200
/// `{mfa_required: true}` when the user has TOTP on and the session waits on `/auth/2fa`.
async fn dev_login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<DevLogin>,
) -> Response {
    let name = body.name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return (StatusCode::BAD_REQUEST, "invalid name").into_response();
    }
    let pool = state.store().pool();
    let user_id = match db::sign_in_identity(
        pool,
        "dev",
        name,
        name,
        None,
        state.config().allow_signup,
        session::now_secs(),
    )
    .await
    {
        Ok(SignIn::Existing(id) | SignIn::Created(id)) => id,
        Ok(SignIn::SignupClosed) => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "signup_disabled" })),
            )
                .into_response();
        }
        Err(e) => return internal(e),
    };
    // Replace any session this browser already had.
    if let Err(e) = session::revoke(&state, &headers).await {
        return internal(e);
    }
    let mfa = match db::totp_enabled(pool, user_id).await {
        Ok(m) => m,
        Err(e) => return internal(e),
    };
    let cookie = match session::issue(&state, user_id, mfa).await {
        Ok(c) => c,
        Err(e) => return internal(e),
    };
    if mfa {
        (
            [(header::SET_COOKIE, cookie)],
            Json(json!({ "mfa_required": true })),
        )
            .into_response()
    } else {
        (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
    }
}
