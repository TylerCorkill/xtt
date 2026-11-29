//! xtt-server — axum HTTP + WebSocket server. OWNER: Eng 1 (backend).
//! See docs/ARCHITECTURE.md §Server for the intended design (board actors, SQLite).

use axum::{Router, routing::get};
use std::net::SocketAddr;
use tower_http::services::{ServeDir, ServeFile};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let web_dir = std::env::var("XTT_WEB_DIR").unwrap_or_else(|_| "web".into());
    let index = ServeFile::new(format!("{web_dir}/index.html"));
    let app = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        // TODO(eng1): .route("/ws/{board_id}", get(ws_handler))
        .route_service("/b/{id}", index.clone())
        .fallback_service(ServeDir::new(&web_dir).fallback(index));

    let addr: SocketAddr = std::env::var("XTT_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8080".into())
        .parse()
        .expect("XTT_ADDR");
    tracing::info!("listening on http://{addr}");
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
