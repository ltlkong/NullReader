//! Read-mostly shared state held in memory and kept fresh by the changes writers announce.

pub mod budget;
mod follow;
pub mod weigh;

use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use moka::sync::Cache;

pub use self::follow::{Follow, follow};
pub use self::weigh::Weigh;

/// Keys held in memory, each read once and then kept by the changes heard.
pub struct Held<K, V> {
    held: Cache<K, V>,
    /// Keys being read, each with whether a change was heard meanwhile.
    reading: Mutex<HashMap<K, bool>>,
    /// It is followed: what it reads is kept.
    kept: AtomicBool,
}

impl<K, V> std::fmt::Debug for Held<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("kept", &self.kept)
            .finish_non_exhaustive()
    }
}

impl<K, V> Held<K, V>
where
    K: Weigh + Hash + Eq + Clone + Send + Sync + 'static,
    V: Weigh + Clone + Send + Sync + 'static,
{
    /// Holding entries that weigh `bytes` in all ([`weigh::weight`]).
    pub fn new(bytes: u64) -> Self {
        Self {
            held: weigh::cache(bytes),
            reading: Mutex::new(HashMap::new()),
            kept: AtomicBool::new(false),
        }
    }

    /// What is held for `key`, if it is.
    pub fn get(&self, key: &K) -> Option<V> {
        self.held.get(key)
    }

    /// What is held for `key`, or what `read` reads, kept when nothing changed it meanwhile.
    ///
    /// # Errors
    /// What `read` fails with, when the key is not held and it is read.
    pub async fn get_or_read<E, F>(&self, key: &K, read: F) -> Result<V, E>
    where
        F: Future<Output = Result<V, E>>,
    {
        let mut values = self
            .get_or_read_all(std::slice::from_ref(key), |_| async {
                read.await.map(|v| vec![v])
            })
            .await?;
        Ok(values.pop().expect("one value per key"))
    }

    /// What is held for each of `keys`, in their order.
    ///
    /// # Errors
    /// What `read` fails with, when some key is not held and they are read.
    pub async fn get_or_read_all<E, F, R>(&self, keys: &[K], read: F) -> Result<Vec<V>, E>
    where
        F: FnOnce(Vec<K>) -> R,
        R: Future<Output = Result<Vec<V>, E>>,
    {
        let mut values: Vec<Option<V>> = keys.iter().map(|k| self.held.get(k)).collect();
        let missing: Vec<K> = keys
            .iter()
            .zip(&values)
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.clone())
            .collect();
        if missing.is_empty() {
            return Ok(values.into_iter().flatten().collect());
        }
        let keep = self.kept.load(Ordering::Acquire);
        if keep {
            let mut reading = self.lock();
            for key in &missing {
                reading.insert(key.clone(), false);
            }
        }
        let read = read(missing.clone()).await;
        if keep {
            // Under the lock every change takes, so a change heard is either marked before this
            // looks, or applied after it kept the value.
            let mut reading = self.lock();
            let changed: Vec<bool> = missing
                .iter()
                .map(|k| reading.remove(k).unwrap_or(true))
                .collect();
            if let Ok(read) = &read {
                for ((key, value), changed) in missing.iter().zip(read).zip(changed) {
                    if !changed {
                        self.held.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        let mut read = read?.into_iter();
        for slot in values.iter_mut().filter(|v| v.is_none()) {
            *slot = read.next();
        }
        Ok(values.into_iter().flatten().collect())
    }

    /// A change of `key` heard: it is `value` now, which is held if the key is.
    pub fn set(&self, key: &K, value: V) {
        self.change(key, |held| *held = value);
    }

    /// A change of `key` heard: `change` the value held for it, if one is.
    pub fn change(&self, key: &K, change: impl FnOnce(&mut V)) {
        let mut reading = self.lock();
        if let Some(changed) = reading.get_mut(key) {
            *changed = true;
        }
        if let Some(mut value) = self.held.get(key) {
            change(&mut value);
            self.held.insert(key.clone(), value);
        }
    }

    /// Drop what is held for `key`: it is read again when asked for.
    pub fn forget(&self, key: &K) {
        let mut reading = self.lock();
        if let Some(changed) = reading.get_mut(key) {
            *changed = true;
        }
        self.held.invalidate(key);
    }

    /// The subscription is made (again).
    pub fn read_afresh(&self) {
        let mut reading = self.lock();
        reading.values_mut().for_each(|changed| *changed = true);
        self.held.invalidate_all();
        self.kept.store(true, Ordering::Release);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<K, bool>> {
        self.reading.lock().expect("reading lock")
    }
}

#[cfg(test)]
#[path = "../../tests/unit/held/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/support/held/mod.rs"]
mod kept;
