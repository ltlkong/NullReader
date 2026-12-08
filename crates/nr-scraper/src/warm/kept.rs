use std::collections::HashMap;
use std::collections::hash_map::Entry as Slot;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use futures::FutureExt;
use futures::future::BoxFuture;
use nr_shared::held::weigh::{Weigh, weight};
use nr_shared::model::{ProxyRef, WarmId, WarmKey};
use nr_shared::registry::Changes;

use crate::interfaces::helpers::AbortOnDrop;

/// Values kept after a step that went well, for the next step that is the same visitor: a warm
/// route's on its origin through its exit, or a step of the same session. Each is taken out whole
/// while a step uses it and kept again only once that step went well. They are kept while they fit
/// in `most_bytes` ([`nr_shared::held::weigh::weight`]), the one kept longest ago dropped first
/// (2026-12-07: no timer: a value is kept as long as memory allows). A warm state's is kept
/// only while it is warm: it is withdrawn once what it was kept with tells it closed
/// ([`Kept::keep_warm`]).
pub(crate) struct Kept<T> {
    most_bytes: u64,
    state: Arc<Mutex<State<T>>>,
    /// Told whenever the warm states listed may have changed.
    changes: Changes,
}

impl<T> std::fmt::Debug for Kept<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept")
            .field("most_bytes", &self.most_bytes)
            .field("changes", &self.changes)
            .finish_non_exhaustive()
    }
}

/// What a value is kept for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum For {
    /// A warm state: what tells it apart ([`WarmKey::id`]), held.
    Warm(String, Option<(String, Option<String>)>),
    /// A session: the key its bundle is stored under.
    Session(String),
}

fn warm((origin, exit): WarmId<'_>) -> For {
    For::Warm(
        origin.to_string(),
        exit.map(|(seed, url)| (seed.to_string(), url.map(str::to_string))),
    )
}

struct Entry<T> {
    /// The warm state it is listed as; none for a session's.
    listed: Option<WarmKey>,
    value: T,
    /// What it weighs, as it was kept.
    weighs: u64,
    /// Its place in the order values were kept.
    kept: u64,
    /// A warm state's watch of its close, which withdraws it then; held to stop with the entry.
    _watch: Option<AbortOnDrop<()>>,
}

struct State<T> {
    entries: HashMap<For, Entry<T>>,
    /// What the entries weigh in all.
    bytes: u64,
    /// The place the next value kept takes.
    next: u64,
}

impl<T: Weigh + Send + 'static> Kept<T> {
    /// Values kept while they weigh `most_bytes` at most.
    pub(crate) fn new(most_bytes: u64) -> Self {
        Self {
            most_bytes,
            state: Arc::new(Mutex::new(State {
                entries: HashMap::new(),
                bytes: 0,
                next: 0,
            })),
            changes: Changes::default(),
        }
    }

    /// Told whenever what [`Self::keys`] lists may have changed.
    pub(crate) fn changes(&self) -> Changes {
        self.changes.clone()
    }

    fn state(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().expect("kept lock")
    }

    /// Take the value kept for the warm state on `origin` through `proxy` (none: directly).
    pub(crate) fn take_warm(&self, origin: &str, proxy: Option<&ProxyRef>) -> Option<T> {
        let taken = self.take(&warm(WarmKey::id_of(origin, proxy)));
        if taken.is_some() {
            self.changes.changed();
        }
        taken
    }

    /// Take the value kept for the session stored under `key`.
    pub(crate) fn take_session(&self, key: &str) -> Option<T> {
        self.take(&For::Session(key.to_string()))
    }

    fn take(&self, what: &For) -> Option<T> {
        let mut state = self.state();
        let entry = state.entries.remove(what)?;
        state.bytes -= entry.weighs;
        Some(entry.value)
    }

    /// Keep `value` for the warm state `key`, listed as it went out this time, in place of what was
    /// kept for it, until `closed` tells that none of the connections it was kept with is open (a
    /// connection lasts until its exit or site closes it: 2026-12-07), when it is withdrawn.
    /// One none of whose connections is open now is not kept.
    pub(crate) fn keep_warm(&self, key: WarmKey, value: T, mut closed: BoxFuture<'static, ()>) {
        if (&mut closed).now_or_never().is_some() {
            return;
        }
        let weighs = u64::from(weight(&key, &value));
        self.keep(warm(key.id()), Some((key, closed)), value, weighs);
    }

    /// Keep `value` for the session stored under `key`, in place of what was kept for it.
    pub(crate) fn keep_session(&self, key: String, value: T) {
        let weighs = u64::from(weight(&key, &value));
        self.keep(For::Session(key), None, value, weighs);
    }

    fn keep(
        &self,
        what: For,
        listed: Option<(WarmKey, BoxFuture<'static, ()>)>,
        value: T,
        weighs: u64,
    ) {
        let mut listing = false;
        // What is no longer kept, dropped once the lock is let go.
        let mut dropped = Vec::new();
        {
            let mut state = self.state();
            let kept = state.next;
            state.next += 1;
            // Its watch starts under the lock, so it finds the entry it withdraws.
            let (listed, watch) = match listed {
                Some((key, closed)) => (Some(key), Some(self.watch(what.clone(), kept, closed))),
                None => (None, None),
            };
            let entry = Entry {
                listed,
                value,
                weighs,
                kept,
                _watch: watch,
            };
            // A state listed anew, or as it went out otherwise (its exit's place, its address).
            listing |= entry.listed.is_some()
                && state.entries.get(&what).and_then(|e| e.listed.as_ref()) != entry.listed.as_ref();
            if let Some(old) = state.entries.insert(what, entry) {
                state.bytes -= old.weighs;
                dropped.push(old);
            }
            state.bytes += weighs;
            while state.bytes > self.most_bytes {
                let Some(stalest) = state
                    .entries
                    .iter()
                    .min_by_key(|(_, e)| e.kept)
                    .map(|(what, _)| what.clone())
                else {
                    break;
                };
                if let Some(old) = state.entries.remove(&stalest) {
                    state.bytes -= old.weighs;
                    listing |= old.listed.is_some();
                    dropped.push(old);
                }
            }
        }
        if listing {
            self.changes.changed();
        }
        drop(dropped);
    }

    /// Withdraw the warm state kept `what` in place `kept` once `closed` resolves, unless it was
    /// taken, dropped or kept again meanwhile (its watch then stops with it). The close is the
    /// connections' own event: no timer, no asking.
    fn watch(&self, what: For, kept: u64, closed: BoxFuture<'static, ()>) -> AbortOnDrop<()> {
        let held: Weak<Mutex<State<T>>> = Arc::downgrade(&self.state);
        let changes = self.changes.clone();
        AbortOnDrop(tokio::spawn(async move {
            closed.await;
            let Some(held) = held.upgrade() else { return };
            let withdrawn = {
                let mut state = held.lock().expect("kept lock");
                let withdrawn = match state.entries.entry(what) {
                    Slot::Occupied(entry) if entry.get().kept == kept => Some(entry.remove()),
                    _ => None,
                };
                if let Some(entry) = &withdrawn {
                    state.bytes -= entry.weighs;
                }
                withdrawn
            };
            if withdrawn.is_some() {
                changes.changed();
            }
            // Its value goes once the lock is let go; with it this watch, which ends here.
            drop(withdrawn);
        }))
    }

    /// The warm states kept, in a fixed order, for the registry.
    pub(crate) fn keys(&self) -> Vec<WarmKey> {
        let mut keys: Vec<WarmKey> = self
            .state()
            .entries
            .values()
            .filter_map(|e| e.listed.clone())
            .collect();
        super::in_order(&mut keys);
        keys
    }
}

#[cfg(test)]
#[path = "../../tests/unit/warm/kept.rs"]
mod tests;
