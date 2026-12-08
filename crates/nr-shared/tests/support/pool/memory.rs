use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use nr_shared::pool::{ItemState, PoolItem, PoolStore};
use nr_shared::stores::{BusError, Hear, Heard};

#[derive(Default)]
struct State {
    /// Open items, the oldest first: by the time each was set, then in offer order.
    open: Vec<(u64, PoolItem)>,
    /// Claimed items with the time each was claimed.
    claimed: HashMap<String, (u64, PoolItem)>,
}

impl State {
    fn set_open(&mut self, at_ms: u64, item: PoolItem) {
        let after = self.open.partition_point(|(at, _)| *at <= at_ms);
        self.open.insert(after, (at_ms, item));
    }
}

/// In-process pool with the same semantics as the Valkey one.
#[derive(Default)]
pub struct MemoryPoolStore {
    pools: Mutex<HashMap<String, State>>,
    /// Each follower with the pool it follows.
    followers: Mutex<Vec<(String, Hear<()>)>>,
}

impl std::fmt::Debug for MemoryPoolStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryPoolStore").finish_non_exhaustive()
    }
}

impl MemoryPoolStore {
    /// How many items in `pool` wait open.
    pub fn open_len(&self, pool: &str) -> usize {
        self.pools
            .lock()
            .unwrap()
            .get(pool)
            .map_or(0, |s| s.open.len())
    }

    /// How many items in `pool` are claimed.
    pub fn claimed_len(&self, pool: &str) -> usize {
        self.pools
            .lock()
            .unwrap()
            .get(pool)
            .map_or(0, |s| s.claimed.len())
    }

    /// Set `item` open at `now_ms` and announce it, unless its id is there (open or claimed), at
    /// once.
    pub fn offer_now(&self, pool: &str, item: PoolItem, now_ms: u64) -> bool {
        {
            let mut pools = self.pools.lock().unwrap();
            let state = pools.entry(pool.to_string()).or_default();
            if state.claimed.contains_key(&item.id)
                || state.open.iter().any(|(_, open)| open.id == item.id)
            {
                return false;
            }
            state.set_open(now_ms, item);
        }
        for (name, hear) in self.followers.lock().unwrap().iter_mut() {
            if name == pool {
                hear(Heard::Change(()));
            }
        }
        true
    }

    /// The claim task management's claims make, at once.
    pub fn claim_now(
        &self,
        pool: &str,
        prefer: &[String],
        max: usize,
        now_ms: u64,
    ) -> Vec<PoolItem> {
        let mut pools = self.pools.lock().unwrap();
        let state = pools.entry(pool.to_string()).or_default();
        let preferred = |item: &PoolItem| item.tag.as_ref().is_some_and(|tag| prefer.contains(tag));
        let mut picked: Vec<usize> = (0..state.open.len())
            .filter(|&i| preferred(&state.open[i].1))
            .take(max)
            .collect();
        let chosen: HashSet<usize> = picked.iter().copied().collect();
        picked.extend(
            (0..state.open.len())
                .filter(|i| !chosen.contains(i) && state.open[*i].1.tag.is_none())
                .take(max - picked.len()),
        );
        picked.sort_unstable_by(|a, b| b.cmp(a));

        let mut items = Vec::with_capacity(picked.len());
        for index in picked {
            let (_, item) = state.open.remove(index);
            state
                .claimed
                .insert(item.id.clone(), (now_ms, item.clone()));
            items.push(item);
        }
        items.reverse();
        items
    }

    /// Where an item stands.
    pub fn state_of(&self, pool: &str, id: &str) -> ItemState {
        let pools = self.pools.lock().unwrap();
        match pools.get(pool) {
            Some(s) if s.claimed.contains_key(id) => ItemState::Claimed,
            Some(s) if s.open.iter().any(|(_, item)| item.id == id) => ItemState::Open,
            _ => ItemState::Absent,
        }
    }

    /// Remove an item, open or claimed, saying where it stood.
    pub fn take(&self, pool: &str, id: &str) -> ItemState {
        let mut pools = self.pools.lock().unwrap();
        let Some(state) = pools.get_mut(pool) else {
            return ItemState::Absent;
        };
        if state.claimed.remove(id).is_some() {
            return ItemState::Claimed;
        }
        match state.open.iter().position(|(_, item)| item.id == id) {
            Some(at) => {
                state.open.remove(at);
                ItemState::Open
            }
            None => ItemState::Absent,
        }
    }
}

#[async_trait]
impl PoolStore for MemoryPoolStore {
    async fn complete(&self, pool: &str, id: &str) -> Result<(), BusError> {
        self.take(pool, id);
        Ok(())
    }

    async fn states(&self, pool: &str, ids: &[String]) -> Result<Vec<ItemState>, BusError> {
        Ok(ids.iter().map(|id| self.state_of(pool, id)).collect())
    }

    async fn waiting(&self, pool: &str) -> Result<u64, BusError> {
        let behind = nr_shared::pool::behind(0);
        let pools = self.pools.lock().unwrap();
        Ok(pools.get(pool).map_or(0, |s| {
            s.open.iter().filter(|(at, _)| *at < behind).count() as u64
        }))
    }

    /// Subscribed at once: the first thing heard.
    fn follow(&self, pool: &str, _shutdown: CancellationToken, mut hear: Hear<()>) {
        hear(Heard::Subscribed);
        self.followers
            .lock()
            .unwrap()
            .push((pool.to_string(), hear));
    }
}

#[cfg(test)]
#[path = "../../unit/pool/memory.rs"]
mod tests;
