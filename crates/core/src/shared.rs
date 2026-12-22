//! What several ask for at the same time: one answer for all, or one after the other.

use crate::error::Result;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    hash::Hash,
    path::PathBuf,
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{
    sync::{OnceCell, OwnedMutexGuard},
    time::sleep,
};

/// Answers that are still being found, by question.
pub struct Shared<K, T>(Mutex<HashMap<K, Weak<OnceCell<T>>>>);

impl<K, T> Default for Shared<K, T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Hash + Eq, T: Clone + Send + Sync + 'static> Shared<K, T> {
    /// The first to come finds the answer, the others wait for it. It is gone with the last of them.
    pub async fn get(&self, what: K, find: impl Future<Output = Result<T>>) -> Result<T> {
        Ok(self.cell(what).get_or_try_init(|| find).await?.clone())
    }

    /// The same, and those who come within `time` have it too.
    pub async fn keep(&self, what: K, time: Duration, find: impl Future<Output = Result<T>>) -> Result<T> {
        let cell = self.cell(what);
        let fresh = !cell.initialized();
        let found = cell.get_or_try_init(|| find).await?.clone();
        if fresh {
            tokio::spawn(async move {
                sleep(time).await;
                drop(cell);
            });
        }
        Ok(found)
    }

    fn cell(&self, what: K) -> Arc<OnceCell<T>> {
        let mut cells = self.0.lock();
        cells.retain(|_, cell| cell.strong_count() > 0);
        let known = cells.get(&what).and_then(Weak::upgrade);
        known.unwrap_or_else(|| {
            let cell = Arc::default();
            cells.insert(what, Arc::downgrade(&cell));
            cell
        })
    }
}

/// One at a time in each folder, the first to come first.
#[derive(Default)]
pub struct Turnstile(Mutex<HashMap<PathBuf, Weak<Alone>>>);

type Alone = tokio::sync::Mutex<()>;

impl Turnstile {
    pub async fn lock(&self, folder: PathBuf) -> OwnedMutexGuard<()> {
        let alone = {
            let mut folders = self.0.lock();
            folders.retain(|_, alone| alone.strong_count() > 0);
            let known = folders.get(&folder).and_then(Weak::upgrade);
            known.unwrap_or_else(|| {
                let alone = Arc::<Alone>::default();
                folders.insert(folder, Arc::downgrade(&alone));
                alone
            })
        };
        alone.lock_owned().await
    }
}
