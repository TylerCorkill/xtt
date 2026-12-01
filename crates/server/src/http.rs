//! HTTP routes: static client, health, board export, WS upgrade.

use crate::AppState;
use crate::board::{self, BoardCmd, ExportData};
use crate::validate::valid_board_id;
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::sync::oneshot;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

pub fn router(state: AppState) -> Router {
    let web_dir = state.config().web_dir.clone();
    let index = ServeFile::new(web_dir.join("index.html"));
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/ws/{board_id}", get(crate::ws::upgrade))
        .route("/api/boards/{id}/export", get(export))
        .merge(crate::accounts::routes::router(state.config()))
        .route_service("/b/{id}", index.clone())
        .fallback_service(ServeDir::new(&web_dir).fallback(index))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::host::enforce,
        ))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// `GET /api/boards/{id}/export` → `{ board_id, seq, elements: [...] }` with live
/// (non-deleted) elements in paint order. Per-field LWW stamps are omitted.
async fn export(Path(id): Path<String>, State(state): State<AppState>) -> Response {
    if !valid_board_id(&id) {
        return (StatusCode::BAD_REQUEST, "invalid board id").into_response();
    }
    let data = match from_actor(&state, &id).await {
        Some(d) => d,
        None => match board::load(state.store(), &id, 0, 0).await {
            Ok(m) => {
                ExportData {
                    seq: m.seq,
                    elements: m.doc.visible_sorted().into_iter().cloned().collect(),
                }
            }
            Err(e) => {
                tracing::error!(board_id = %id, error = %e, "export load failed");
                return (StatusCode::INTERNAL_SERVER_ERROR, "load failed").into_response();
            }
        },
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

async fn from_actor(state: &AppState, id: &str) -> Option<ExportData> {
    let board = state.registry().get(id)?;
    let (reply, rx) = oneshot::channel();
    board.send(BoardCmd::Export { reply }).await.ok()?;
    rx.await.ok()
}
