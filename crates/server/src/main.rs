//! xtt-server binary. Env: XTT_ADDR, XTT_WEB_DIR, XTT_DB (see config.rs), RUST_LOG (default `info`).
//! SIGTERM or Ctrl-C shuts down gracefully (`xtt_server::serve`) and exits 0.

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

    let config = xtt_server::Config::from_env()?;
    xtt_server::run(config, xtt_server::shutdown_signal()).await
}
