//! xtt-server — axum HTTP + WebSocket server. OWNER: Eng 1 (backend).
//! See docs/ARCHITECTURE.md §Server.
//!
//! In-process use (tests, QA harnesses):
//! ```no_run
//! # async fn demo() -> anyhow::Result<()> {
//! let cfg = xtt_server::Config { db_path: "/tmp/x.db".into(), ..Default::default() };
//! let (router, state) = xtt_server::build_app(cfg).await?;
//! let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
//! let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
//! let server = tokio::spawn(xtt_server::serve(listener, router, state, async { let _ = stop_rx.await; }));
//! // ... connect to ws://<addr>/ws/<board> ...
//! let _ = stop_tx.send(());
//! server.await??; // all boards snapshotted, DB closed
//! # Ok(()) }
//! ```

pub mod accounts;
pub mod acl;
pub mod board;
pub mod config;
pub mod host;
pub mod http;
pub mod legacy;
pub mod ratelimit;
pub mod registry;
pub mod store;
pub mod thumbnail;
pub mod validate;
pub mod ws;

pub use config::Config;

use axum::Router;
use axum::serve::ListenerExt;
use registry::Registry;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use store::Store;
use tokio::sync::watch;

#[derive(Clone)]
pub struct AppState {
    inner: Arc<Inner>,
}

struct Inner {
    config: Arc<Config>,
    registry: Registry,
    store: Store,
    shutdown: watch::Sender<bool>,
    next_conn: AtomicU64,
    /// Wrong TOTP codes per session (`accounts::totp`).
    mfa_failures: ratelimit::KeyedLimiter<[u8; 32]>,
}

impl AppState {
    pub fn config(&self) -> &Arc<Config> {
        &self.inner.config
    }
    pub fn registry(&self) -> &Registry {
        &self.inner.registry
    }
    pub fn store(&self) -> &Store {
        &self.inner.store
    }
    pub(crate) fn next_conn_id(&self) -> u64 {
        self.inner.next_conn.fetch_add(1, Ordering::Relaxed)
    }
    pub(crate) fn mfa_failures(&self) -> &ratelimit::KeyedLimiter<[u8; 32]> {
        &self.inner.mfa_failures
    }
    pub(crate) fn shutdown_rx(&self) -> watch::Receiver<bool> {
        self.inner.shutdown.subscribe()
    }

    /// Tell every WebSocket connection to close (code 1012).
    pub fn begin_shutdown(&self) {
        self.inner.shutdown.send_replace(true);
    }

    /// Close connections, snapshot every active board, flush and close the DB.
    pub async fn shutdown(&self) {
        self.begin_shutdown();
        self.inner.registry.shutdown_all().await;
        self.inner.store.close().await;
        tracing::info!("shutdown complete");
    }
}

/// Open the DB and build the router + shared state.
pub async fn build_app(config: Config) -> anyhow::Result<(Router, AppState)> {
    config.validate()?;
    let config = Arc::new(config);
    let store = Store::open(&config.db_path).await?;
    let registry = Registry::new(config.clone(), store.clone());
    let (shutdown, _) = watch::channel(false);
    let state = AppState {
        inner: Arc::new(Inner {
            config,
            registry,
            store,
            shutdown,
            next_conn: AtomicU64::new(1),
            mfa_failures: accounts::totp::failure_limiter(),
        }),
    };
    Ok((http::router(state.clone()), state))
}

/// Bind `config.addr` and serve until `signal` resolves, then shut down gracefully. What the
/// binary runs, with [`shutdown_signal`].
pub async fn run(
    config: Config,
    signal: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let addr = config.addr;
    tracing::info!(db = %config.db_path.display(), web = %config.web_dir.display(), "starting");
    let (router, state) = build_app(config).await?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("listening on http://{}", listener.local_addr()?);
    serve(listener, router, state, signal).await
}

/// Resolves on SIGTERM (what Fly and most supervisors send) or Ctrl-C / SIGINT.
pub async fn shutdown_signal() {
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
        _ = ctrl_c => tracing::info!("SIGINT received"),
        _ = term => tracing::info!("SIGTERM received"),
    }
}

/// Serve until `signal` resolves, then shut down gracefully:
/// 1. stop accepting, and tell every WebSocket to close (1012; clients reconnect);
/// 2. let in-flight HTTP requests finish, for at most `config.shutdown_drain`;
/// 3. have every board actor flush its pending writes and snapshot ([`AppState::shutdown`]);
/// 4. close the DB (final WAL checkpoint).
pub async fn serve(
    listener: tokio::net::TcpListener,
    router: Router,
    state: AppState,
    signal: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    use std::future::IntoFuture;
    let s = state.clone();
    // Many small WebSocket frames: disable Nagle so they aren't held back waiting on delayed ACKs.
    let listener = listener.tap_io(|tcp| {
        if let Err(e) = tcp.set_nodelay(true) {
            tracing::warn!(error = %e, "failed to set TCP_NODELAY");
        }
    });
    let (fired_tx, fired_rx) = tokio::sync::oneshot::channel::<()>();
    let server = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            signal.await;
            tracing::info!("shutdown signal received");
            s.begin_shutdown();
            let _ = fired_tx.send(());
        })
        .into_future();
    // Counts from the signal; never fires if the server stops on its own (an error).
    let drain = state.config().shutdown_drain;
    let drain_deadline = async move {
        match fired_rx.await {
            Ok(()) => tokio::time::sleep(drain).await,
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        r = server => r?,
        () = drain_deadline => {
            tracing::warn!(?drain, "HTTP connections still open after the drain timeout; closing them");
        }
    }
    state.shutdown().await;
    Ok(())
}
