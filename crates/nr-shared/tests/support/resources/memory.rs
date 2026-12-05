//! [`ResourceHeadStore`] in process memory, for tests.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::Instant;

use nr_shared::bus::BusError;
use nr_shared::resources::{BODY_PUT_AGAIN_AFTER_MS, Head, Kept, ResourceHeadStore, head_kept_ms};

/// The heads and the bodies' markers in memory.
#[derive(Default)]
pub struct MemoryResourceHeadStore {
    state: Mutex<State>,
}

impl std::fmt::Debug for MemoryResourceHeadStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryResourceHeadStore")
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct State {
    /// Entry key -> its head, and when it expires.
    heads: HashMap<String, (Head, Instant)>,
    /// Digest -> its body's storage key, and when the marker expires.
    puts: HashMap<String, (String, Instant)>,
}

/// What is in `map` under `key` and not expired.
fn live<'a, T>(map: &'a HashMap<String, (T, Instant)>, key: &str) -> Option<&'a T> {
    map.get(key)
        .filter(|(_, until)| *until > Instant::now())
        .map(|(value, _)| value)
}

impl MemoryResourceHeadStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("state lock")
    }
}

#[async_trait]
impl ResourceHeadStore for MemoryResourceHeadStore {
    async fn head(&self, entry_key: &str) -> Result<Option<Head>, BusError> {
        Ok(live(&self.lock().heads, entry_key).cloned())
    }

    async fn body_put(&self, digest: &str) -> Result<Option<String>, BusError> {
        Ok(live(&self.lock().puts, digest).cloned())
    }

    async fn keep(
        &self,
        entry_key: &str,
        kept: &Kept,
        context: &str,
        most: usize,
        ttl: Duration,
        body_put: bool,
    ) -> Result<(), BusError> {
        let mut state = self.lock();
        let mut brought_by = live(&state.heads, entry_key)
            .filter(|before| before.digest == kept.digest)
            .map_or_default(|before| before.brought_by.clone());
        if !brought_by.iter().any(|c| c == context) && brought_by.len() < most.max(1) {
            brought_by.push(context.to_string());
        }
        let head = Head {
            policy: kept.policy.clone(),
            every_visitor_alike: kept.every_visitor_alike,
            digest: kept.digest.clone(),
            body: kept.body.clone(),
            brought_by,
        };
        let now = Instant::now();
        let until = now + Duration::from_millis(head_kept_ms(ttl));
        state.heads.insert(entry_key.to_string(), (head, until));
        if body_put {
            state.puts.insert(
                kept.digest.clone(),
                (
                    kept.body.clone(),
                    now + Duration::from_millis(BODY_PUT_AGAIN_AFTER_MS),
                ),
            );
        }
        Ok(())
    }

    async fn forget_body(&self, digest: &str) -> Result<(), BusError> {
        self.lock().puts.remove(digest);
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../unit/resources/memory.rs"]
mod tests;
