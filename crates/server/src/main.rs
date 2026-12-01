//! xtt-server binary. Env: XTT_ADDR, XTT_WEB_DIR, XTT_DB (see config.rs), RUST_LOG (default `info`).

use xtt_server::{Config, build_app, serve};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Log lines are written on a background thread so board actors never block on stdout.
    // `_log_guard` flushes what's buffered when main returns.
    let (writer, _log_guard) = tracing_appender::non_blocking(std::io::stdout());
    tracing_subscriber::fmt()
        .with_writer(writer)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let config = Config::from_env()?;
    let addr = config.addr;
    tracing::info!(db = %config.db_path.display(), web = %config.web_dir.display(), "starting");
    let (router, state) = build_app(config).await?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("listening on http://{addr}");
    serve(listener, router, state, shutdown_signal()).await
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
}
