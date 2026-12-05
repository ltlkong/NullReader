//! [`BodyStorage`] in process memory, for tests: what is put is got back by its key.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use bytes::Bytes;

use nr_scraper::engine::BodyStorage;

/// The bodies stored, by their keys.
#[derive(Debug, Default)]
pub struct MemoryBodies {
    bodies: Mutex<HashMap<String, Bytes>>,
}

impl MemoryBodies {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Bytes>> {
        self.bodies.lock().expect("bodies lock")
    }

    /// The keys stored, in no order.
    pub fn keys(&self) -> Vec<String> {
        self.lock().keys().cloned().collect()
    }

    /// Take what is under `key` away, as a storage that lost it.
    pub fn remove(&self, key: &str) {
        self.lock().remove(key);
    }
}

#[async_trait]
impl BodyStorage for MemoryBodies {
    async fn put(&self, key: &str, body: Bytes) -> Result<(), String> {
        self.lock().insert(key.to_string(), body);
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<Bytes>, String> {
        Ok(self.lock().get(key).cloned())
    }
}
