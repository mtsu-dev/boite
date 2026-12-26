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

/// What is in use, by key. It is gone with the last who holds it.
struct InUse<K, T>(Mutex<HashMap<K, Weak<T>>>);

impl<K, T> Default for InUse<K, T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Hash + Eq, T: Default> InUse<K, T> {
    fn get(&self, key: K) -> Arc<T> {
        let mut all = self.0.lock();
        all.retain(|_, one| one.strong_count() > 0);
        let known = all.get(&key).and_then(Weak::upgrade);
        known.unwrap_or_else(|| {
            let one = Arc::default();
            all.insert(key, Arc::downgrade(&one));
            one
        })
    }
}

/// Answers that are still being found, by question.
pub struct Shared<K, T>(InUse<K, OnceCell<T>>);

impl<K, T> Default for Shared<K, T> {
    fn default() -> Self {
        Self(InUse::default())
    }
}

impl<K: Hash + Eq, T: Clone + Send + Sync + 'static> Shared<K, T> {
    /// The first to come finds the answer, the others wait for it. It is gone with the last of them.
    pub async fn get(&self, what: K, find: impl Future<Output = Result<T>>) -> Result<T> {
        Ok(self.0.get(what).get_or_try_init(|| find).await?.clone())
    }

    /// The same, and those who come within `time` have it too.
    pub async fn keep(&self, what: K, time: Duration, find: impl Future<Output = Result<T>>) -> Result<T> {
        let cell = self.0.get(what);
        let fresh = !cell.initialized();
        let found = cell.get_or_try_init(|| find).await?.clone();
        if fresh {
            host::task::spawn(async move {
                sleep(time).await;
                drop(cell);
            });
        }
        Ok(found)
    }
}

/// One at a time for each key, a folder most often, the first to come first.
pub struct Turnstile<K = PathBuf>(InUse<K, tokio::sync::Mutex<()>>);

impl<K> Default for Turnstile<K> {
    fn default() -> Self {
        Self(InUse::default())
    }
}

impl<K: Hash + Eq> Turnstile<K> {
    pub async fn lock(&self, key: K) -> OwnedMutexGuard<()> {
        self.0.get(key).lock_owned().await
    }
}
