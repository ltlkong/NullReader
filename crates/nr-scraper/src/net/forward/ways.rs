//! The steps that watch their way to a site through a forwarder ([`super::Forwarded::watch_way`]):
//! each stands at its exit while the upstream opens a tunnel to that site
//! ([`crate::interfaces::Noted::at_exit`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::interfaces::{EngineNotes, WayOpening};

/// The steps watching their way through one forwarder.
#[derive(Default)]
pub(super) struct Ways {
    watching: Mutex<Vec<Watcher>>,
    next: AtomicU64,
}

struct Watcher {
    id: u64,
    /// `host:port` (lower case), as a `CONNECT` names it.
    target: String,
    notes: EngineNotes,
}

impl Ways {
    /// The step of `notes` watches its way to `target` (`host:port`) until the watch is dropped.
    pub(super) fn watch(self: &Arc<Self>, target: String, notes: EngineNotes) -> WayWatch {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.lock().push(Watcher {
            id,
            target: target.to_ascii_lowercase(),
            notes,
        });
        WayWatch {
            ways: Arc::downgrade(self),
            id,
        }
    }

    /// A tunnel to `target` is being opened: each step watching its way there stands at its exit
    /// until the openings are dropped.
    pub(super) fn opening(&self, target: &str) -> Vec<WayOpening> {
        self.lock()
            .iter()
            .filter(|w| w.target.eq_ignore_ascii_case(target))
            .map(|w| w.notes.opening_way())
            .collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Watcher>> {
        self.watching.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A step's watch on its way to a site through a forwarder, until dropped.
pub struct WayWatch {
    ways: Weak<Ways>,
    id: u64,
}

impl std::fmt::Debug for WayWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WayWatch")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Drop for WayWatch {
    fn drop(&mut self) {
        if let Some(ways) = self.ways.upgrade() {
            ways.lock().retain(|w| w.id != self.id);
        }
    }
}
