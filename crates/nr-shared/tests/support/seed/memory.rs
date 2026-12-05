//! Seed data in memory, for tests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use nr_shared::bus::{BusError, Hear, Heard};
use nr_shared::seed::{SeedStore, Stored, Swap};

/// Every kind of seed data in memory.
#[derive(Clone)]
pub struct MemorySeedStore {
    kinds: Arc<Mutex<HashMap<String, Stored>>>,
    changed: broadcast::Sender<String>,
    followers: Arc<Mutex<Vec<Hear<String>>>>,
}

impl std::fmt::Debug for MemorySeedStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemorySeedStore")
            .field("kinds", &self.kinds)
            .field("changed", &self.changed)
            .finish_non_exhaustive()
    }
}

impl Default for MemorySeedStore {
    fn default() -> Self {
        Self {
            kinds: Arc::default(),
            changed: broadcast::channel(64).0,
            followers: Arc::default(),
        }
    }
}

impl MemorySeedStore {
    /// Nothing stored, and no follower.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Stored>> {
        self.kinds.lock().expect("kinds lock")
    }

    /// Everything stored of `kind`.
    pub fn stored(&self, kind: &str) -> Stored {
        self.lock().get(kind).cloned().unwrap_or_default()
    }

    /// The messages published from now on (`<kind>\t<stamp>`), as the channel carries them.
    pub fn changes(&self) -> broadcast::Receiver<String> {
        self.changed.subscribe()
    }

    /// Tell every follower `heard`, as the subscription does (made again, lost) or a write would.
    pub fn tell(&self, heard: Heard<String>) {
        let mut followers = self.followers.lock().expect("followers lock");
        for hear in followers.iter_mut() {
            hear(heard.clone());
        }
    }
}

#[async_trait]
impl SeedStore for MemorySeedStore {
    async fn read(&self, kind: &str) -> Result<Stored, BusError> {
        Ok(self.stored(kind))
    }

    async fn names(&self, kind: &str) -> Result<(Option<String>, Vec<String>), BusError> {
        let stored = self.stored(kind);
        Ok((stored.version, stored.sets.into_keys().collect()))
    }

    async fn sets(
        &self,
        kind: &str,
        names: &[String],
    ) -> Result<(Option<String>, Vec<Option<String>>), BusError> {
        let stored = self.stored(kind);
        let sets = names.iter().map(|n| stored.sets.get(n).cloned()).collect();
        Ok((stored.version, sets))
    }

    async fn swap(&self, kind: &str, swap: &Swap<'_>) -> Result<bool, BusError> {
        let mut kinds = self.lock();
        let state = kinds.entry(kind.to_string()).or_default();
        if state.version.as_deref() != swap.read_at {
            return Ok(false);
        }
        if let Some(order) = swap.order {
            state.order = order.to_vec();
        }
        state.sets.extend(swap.write.iter().cloned());
        for name in swap.drop {
            state.sets.remove(name);
        }
        state.version = Some(swap.version.to_string());
        drop(kinds);
        // No one listening is no error, as with a channel.
        let _ = self.changed.send(format!("{kind}\t{}", swap.version));
        self.tell(Heard::Change(kind.to_string()));
        Ok(true)
    }

    fn follow(&self, _shutdown: CancellationToken, mut hear: Hear<String>) {
        hear(Heard::Subscribed);
        self.followers.lock().expect("followers lock").push(hear);
    }
}
