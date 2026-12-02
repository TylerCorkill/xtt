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

/// Serve until `signal` resolves, then shut down gracefully (snapshot all boards).
pub async fn serve(
    listener: tokio::net::TcpListener,
    router: Router,
    state: AppState,
    signal: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let s = state.clone();
    // Many small WebSocket frames: disable Nagle so they aren't held back waiting on delayed ACKs.
    let listener = listener.tap_io(|tcp| {
        if let Err(e) = tcp.set_nodelay(true) {
            tracing::warn!(error = %e, "failed to set TCP_NODELAY");
        }
    });
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            signal.await;
            tracing::info!("shutdown signal received");
            s.begin_shutdown();
        })
        .await?;
    state.shutdown().await;
    Ok(())
}
