//! `BoardRegistry`: board_id → running `BoardActor` inbox. Spawns actors on demand.
//!
//! The lock only guards the map (never held across `.await`); board state itself is owned
//! exclusively by each actor task.

use crate::board::{self, BoardCmd};
use crate::config::Config;
use crate::store::Store;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};

#[derive(Clone)]
pub struct Registry {
    inner: Arc<Inner>,
}

struct Inner {
    boards: Mutex<Boards>,
    next_gen: AtomicU64,
    cfg: Arc<Config>,
    store: Store,
}

#[derive(Default)]
struct Boards {
    map: HashMap<Arc<str>, (u64, mpsc::Sender<BoardCmd>)>,
    closed: bool,
}

impl Registry {
    pub fn new(cfg: Arc<Config>, store: Store) -> Self {
        Self {
            inner: Arc::new(Inner {
                boards: Mutex::new(Boards::default()),
                next_gen: AtomicU64::new(1),
                cfg,
                store,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Boards> {
        self.inner.boards.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Running actor for `id`, spawning one if needed. None once shutdown has begun.
    pub fn get_or_spawn(&self, id: &str) -> Option<mpsc::Sender<BoardCmd>> {
        let mut b = self.lock();
        if b.closed {
            return None;
        }
        if let Some((_, tx)) = b.map.get(id)
            && !tx.is_closed()
        {
            return Some(tx.clone());
        }
        let generation = self.inner.next_gen.fetch_add(1, Ordering::Relaxed);
        let id: Arc<str> = Arc::from(id);
        let tx = board::spawn(
            id.clone(),
            generation,
            self.inner.cfg.clone(),
            self.inner.store.clone(),
            self.clone(),
        );
        b.map.insert(id, (generation, tx.clone()));
        Some(tx)
    }

    /// Running actor for `id`, without spawning.
    pub fn get(&self, id: &str) -> Option<mpsc::Sender<BoardCmd>> {
        self.lock()
            .map
            .get(id)
            .map(|(_, tx)| tx.clone())
            .filter(|tx| !tx.is_closed())
    }

    /// Called by an actor when it exits; ignored if a newer actor already took the slot.
    pub fn remove(&self, id: &str, generation: u64) {
        let mut b = self.lock();
        if b.map.get(id).is_some_and(|(g, _)| *g == generation) {
            b.map.remove(id);
        }
    }

    pub fn active_boards(&self) -> usize {
        self.lock().map.len()
    }

    /// Stop accepting boards, then snapshot + stop every active actor.
    pub async fn shutdown_all(&self) {
        let boards: Vec<_> = {
            let mut b = self.lock();
            b.closed = true;
            b.map.drain().collect()
        };
        tracing::info!(boards = boards.len(), "snapshotting active boards");
        let mut waits = Vec::new();
        for (id, (_, tx)) in boards {
            let (reply, rx) = oneshot::channel();
            // An actor already gone drops `reply` with the command: reported below.
            let _ = tx.send(BoardCmd::Shutdown { reply }).await;
            waits.push((id, rx));
        }
        for (id, rx) in waits {
            if rx.await.is_err() {
                tracing::warn!(board_id = %id, "board exited without confirming shutdown");
            }
        }
    }
}
