//! HTTP routes: static client and account pages, health, board export, WS upgrade.
//!
//! The static files are the Astro build of `frontend/` (`make web`). They are served
//! precompressed when a `.br`/`.gz` sibling exists (written by `scripts/dist-web.sh` in the
//! Docker build), so there is no per-request compression CPU. Caching:
//! `/_astro/<name>.<hash>.<ext>` (every CSS, JS, wasm and SVG file, content-hashed by the
//! build) is immutable for a year; every other static response, the HTML pages above all,
//! is `no-cache`, so a deploy shows up on the next load.

use crate::AppState;
use crate::accounts::session::MaybeUser;
use crate::acl::{self, Denied, UserId};
use crate::board::{self, BoardCmd, ExportData};
use crate::validate::valid_board_id;
use axum::Json;
use axum::Router;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::sync::oneshot;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

pub fn router(state: AppState) -> Router {
    let web_dir = state.config().web_dir.clone();
    let index = ServeFile::new(web_dir.join("index.html"))
        .precompressed_br()
        .precompressed_gzip();
    // No index fallback under /_astro: a stale hashed URL must 404, never cache index.html.
    let assets = ServeDir::new(web_dir.join(ASSETS_DIR))
        .precompressed_br()
        .precompressed_gzip();
    let files = ServeDir::new(&web_dir)
        .precompressed_br()
        .precompressed_gzip()
        .fallback(index.clone());
    let page = |name: &str| {
        ServeFile::new(web_dir.join(name))
            .precompressed_br()
            .precompressed_gzip()
    };
    let statics = Router::new()
        .route_service("/b/{id}", index)
        // Invite landing page; it redeems the token with a POST (accounts/boards.rs).
        .route_service("/i/{token}", page("invite.html"))
        // Sign-in (providers, the `#2fa` code step) and account settings.
        .route_service("/login", page("login.html"))
        .route_service("/account", page("account.html"))
        // My boards (signed out → /login?next=/boards, client side).
        .route_service("/boards", page("boards.html"))
        .nest_service(ASSETS_PATH, assets)
        .fallback_service(files)
        .layer(middleware::from_fn(cache_control));
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/ws/{board_id}", get(crate::ws::upgrade))
        .route("/api/boards/{id}/export", get(export))
        .merge(crate::accounts::routes::router(state.config()))
        .merge(statics)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::host::enforce,
        ))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

const IMMUTABLE: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");
const NO_CACHE: HeaderValue = HeaderValue::from_static("no-cache");

/// Sets `Cache-Control` on static responses: immutable for content-hashed `/_astro/…`
/// files that were found, `no-cache` (revalidate via `Last-Modified`) for everything else.
async fn cache_control(req: Request, next: Next) -> Response {
    let hashed = is_hashed_asset(req.uri().path());
    let mut res = next.run(req).await;
    let ok = res.status().is_success() || res.status() == StatusCode::NOT_MODIFIED;
    let value = if hashed && ok { IMMUTABLE } else { NO_CACHE };
    res.headers_mut().insert(header::CACHE_CONTROL, value);
    res
}

/// Where the Astro build puts its bundled assets (Astro's default `build.assets`, which
/// `frontend/astro.config.mjs` keeps), and the URL path they are served under.
const ASSETS_DIR: &str = "_astro";
const ASSETS_PATH: &str = "/_astro";

/// Shortest content hash Vite writes into an asset's name (`login.B4lpgn0D.js`).
pub const ASSET_HASH_LEN: usize = 8;

/// `/_astro/<name>.<hash>.<ext>`: a path whose bytes can never change. The hash is the
/// base64url segment before the extension, so a file without one (put there by hand)
/// still revalidates.
pub fn is_hashed_asset(path: &str) -> bool {
    let Some(file) = path
        .strip_prefix(ASSETS_PATH)
        .and_then(|p| p.strip_prefix('/'))
    else {
        return false;
    };
    let Some((stem, ext)) = file.rsplit_once('.') else {
        return false;
    };
    let Some((name, hash)) = stem.rsplit_once('.') else {
        return false;
    };
    !file.contains('/')
        && !name.is_empty()
        && !ext.is_empty()
        && hash.len() >= ASSET_HASH_LEN
        && hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `GET /api/boards/{id}/export` → `{ board_id, seq, elements: [...] }` with live
/// (non-deleted) elements in paint order. Per-field LWW stamps are omitted.
///
/// Same access rule as joining (never claims): the running actor's ACL, otherwise the DB's.
/// Refused with 401/403 `{error: "sign_in_required" | "forbidden"}`.
async fn export(
    Path(id): Path<String>,
    State(state): State<AppState>,
    MaybeUser(session): MaybeUser,
) -> Response {
    if !valid_board_id(&id) {
        return (StatusCode::BAD_REQUEST, "invalid board id").into_response();
    }
    let user = session.map(|s| s.user.id);
    let res = match from_actor(&state, &id, user).await {
        Some(r) => r,
        None => match board::load(state.store(), &id, 0, 0).await {
            Ok(m) => acl::decide(
                m.acl.as_ref(),
                user,
                m.seq,
                true,
                state.config().allow_unowned_boards,
            )
                .as_read()
                .map(|()| ExportData {
                    seq: m.seq,
                    elements: m.doc.visible_sorted().into_iter().cloned().collect(),
                }),
            Err(e) => {
                tracing::error!(board_id = %id, error = %e, "export load failed");
                return (StatusCode::INTERNAL_SERVER_ERROR, "load failed").into_response();
            }
        },
    };
    let data = match res {
        Ok(d) => d,
        Err(d) => {
            let status = match d {
                Denied::SignInRequired => StatusCode::UNAUTHORIZED,
                Denied::Forbidden => StatusCode::FORBIDDEN,
            };
            return (status, Json(serde_json::json!({ "error": d.slug() }))).into_response();
        }
    };
    let elements: Vec<serde_json::Value> = data
        .elements
        .iter()
        .filter_map(|e| serde_json::to_value(e).ok())
        .map(|mut v| {
            if let Some(o) = v.as_object_mut() {
                o.remove("stamps");
            }
            v
        })
        .collect();
    Json(serde_json::json!({ "board_id": id, "seq": data.seq, "elements": elements }))
        .into_response()
}

async fn from_actor(state: &AppState, id: &str, user: Option<UserId>) -> Option<Result<ExportData, Denied>> {
    let board = state.registry().get(id)?;
    let (reply, rx) = oneshot::channel();
    board.send(BoardCmd::Export { user, reply }).await.ok()?;
    rx.await.ok()
}
