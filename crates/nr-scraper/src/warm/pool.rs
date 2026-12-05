//! Parked pages: browser tabs left open on a site after a successful job, for the next job on the
//! same site and exit to continue in.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nr_shared::model::{ProxyRef, WarmKey};
use nr_shared::registry::Changes;
use tokio::sync::Notify;
use tokio::time::Instant;

use super::sweeper::Expiring;

#[derive(Debug, Clone, Copy)]
pub struct WarmLimits {
    /// The most parked at once, until [`WarmPool::set_most_parked`] moves it.
    pub max_parked: usize,
    pub idle_ttl: Duration,
    pub max_uses: u32,
}

/// A value taken out of the pool, with how many jobs it already served.
#[derive(Debug)]
pub struct Lease<T> {
    pub value: T,
    pub uses: u32,
    pub generation: u64,
}

struct Entry<T> {
    key: WarmKey,
    value: T,
    uses: u32,
    generation: u64,
    parked_at: Instant,
}

struct State<T> {
    /// Oldest parked first.
    entries: Vec<Entry<T>>,
    /// Generations up to this one are dead.
    retired: u64,
}

type Dispose<T> = Box<dyn Fn(T) + Send + Sync>;

pub struct WarmPool<T> {
    limits: WarmLimits,
    /// The most parked at once now.
    most: AtomicUsize,
    state: Mutex<State<T>>,
    dispose: Dispose<T>,
    /// Told whenever the parked values (so the origins) may have changed.
    changes: Changes,
    filled: Arc<Notify>,
}

impl<T> std::fmt::Debug for WarmPool<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WarmPool")
            .field("limits", &self.limits)
            .field("most", &self.most)
            .field("changes", &self.changes)
            .field("filled", &self.filled)
            .finish_non_exhaustive()
    }
}

impl<T: Send + 'static> WarmPool<T> {
    pub fn new(limits: WarmLimits, dispose: impl Fn(T) + Send + Sync + 'static) -> Self {
        Self {
            limits,
            most: AtomicUsize::new(limits.max_parked),
            state: Mutex::new(State {
                entries: Vec::new(),
                retired: 0,
            }),
            dispose: Box::new(dispose),
            changes: Changes::default(),
            filled: Arc::default(),
        }
    }

    pub fn limits(&self) -> WarmLimits {
        WarmLimits {
            max_parked: self.most.load(Ordering::Relaxed),
            ..self.limits
        }
    }

    /// Park at most `most` values from now on; the least recently parked beyond it are disposed at
    /// once.
    pub fn set_most_parked(&self, most: usize) {
        self.most.store(most, Ordering::Relaxed);
        let evicted: Vec<T> = {
            let mut state = self.state();
            let over = state.entries.len().saturating_sub(most);
            state.entries.drain(..over).map(|e| e.value).collect()
        };
        if !evicted.is_empty() {
            self.changes.changed();
        }
        for v in evicted {
            (self.dispose)(v);
        }
    }

    /// Told whenever what [`Self::keys`] lists may have changed.
    pub fn changes(&self) -> Changes {
        self.changes.clone()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State<T>> {
        self.state.lock().expect("state lock")
    }

    /// Remove matching entries from the state and dispose them outside the lock.
    fn remove_where(&self, mut pred: impl FnMut(&Entry<T>, Instant, u64) -> bool) {
        let now = Instant::now();
        let removed: Vec<T> = {
            let mut state = self.state();
            let retired = state.retired;
            let (gone, kept): (Vec<_>, Vec<_>) =
                state.entries.drain(..).partition(|e| pred(e, now, retired));
            state.entries = kept;
            gone.into_iter().map(|e| e.value).collect()
        };
        if !removed.is_empty() {
            self.changes.changed();
        }
        for v in removed {
            (self.dispose)(v);
        }
    }

    fn expired(&self, e: &Entry<T>, now: Instant, retired: u64) -> bool {
        e.generation <= retired
            || now.saturating_duration_since(e.parked_at) >= self.limits.idle_ttl
    }

    /// Dispose everything idle for too long.
    pub fn purge(&self) {
        self.remove_where(|e, now, retired| self.expired(e, now, retired));
    }

    /// Take the most recently parked live value on `origin` through `proxy` (none: directly; [`WarmKey::holds`]: the same seed and address, so two exits of a rotating seed never share a
    /// page), exclusively.
    pub fn take(&self, origin: &str, proxy: Option<&ProxyRef>) -> Option<Lease<T>> {
        self.purge();
        let mut state = self.state();
        let index = state
            .entries
            .iter()
            .rposition(|e| e.key.holds(origin, proxy))?;
        let e = state.entries.remove(index);
        drop(state);
        self.changes.changed();
        Some(Lease {
            value: e.value,
            uses: e.uses,
            generation: e.generation,
        })
    }

    /// Park a value after a successful job.
    pub fn park(&self, key: WarmKey, value: T, uses: u32, generation: u64) {
        let now = Instant::now();
        let most = self.most.load(Ordering::Relaxed);
        let evicted: Vec<T> = {
            let mut state = self.state();
            if uses >= self.limits.max_uses || generation <= state.retired || most == 0 {
                drop(state);
                (self.dispose)(value);
                return;
            }
            if state.entries.is_empty() {
                self.filled.notify_one();
            }
            state.entries.push(Entry {
                key,
                value,
                uses,
                generation,
                parked_at: now,
            });
            let over = state.entries.len().saturating_sub(most);
            state.entries.drain(..over).map(|e| e.value).collect()
        };
        self.changes.changed();
        for v in evicted {
            (self.dispose)(v);
        }
    }

    /// Everything of `generation` and older is dead: dispose it now and refuse to park it later.
    pub fn retire(&self, generation: u64) {
        {
            let mut state = self.state();
            state.retired = state.retired.max(generation);
        }
        self.remove_where(|e, _, retired| e.generation <= retired);
    }

    /// Take every value out, for an orderly async close at shutdown.
    pub fn drain(&self) -> Vec<T> {
        let drained: Vec<T> = self.state().entries.drain(..).map(|e| e.value).collect();
        self.changes.changed();
        drained
    }

    /// The warm states with a live parked value, each once, in a fixed order, for the registry.
    pub fn keys(&self) -> Vec<WarmKey> {
        let now = Instant::now();
        let state = self.state();
        let mut keys: Vec<WarmKey> = Vec::new();
        for e in state.entries.iter().rev() {
            if !self.expired(e, now, state.retired) && !keys.iter().any(|k| k.same(&e.key)) {
                keys.push(e.key.clone());
            }
        }
        super::in_order(&mut keys);
        keys
    }

    pub fn len(&self) -> usize {
        self.state().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<T: Send + 'static> Expiring for WarmPool<T> {
    fn next_expiry(&self) -> Option<Instant> {
        let state = self.state();
        state
            .entries
            .iter()
            .map(|e| e.parked_at + self.limits.idle_ttl)
            .min()
    }

    fn sweep(&self) {
        self.purge();
    }

    fn filled(&self) -> Arc<Notify> {
        self.filled.clone()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/warm/pool.rs"]
mod tests;
