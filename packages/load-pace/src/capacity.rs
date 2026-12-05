//! A capacity: how much of one kind of work runs at once, moved each second by its [`Pace`], with
//! semaphore permits as places.
//!
//! A held permit is never taken back: when the capacity shrinks, the shortfall is owed and settled
//! as permits return. Growth pays that debt first.

use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio_metrics::TaskMonitor;

use crate::curve::{Pace, Sample};

/// A capacity for one kind of work, moved by the process's load. Clones share the same capacity.
#[derive(Clone)]
pub struct Capacity {
    shared: Arc<Shared>,
}

/// What a capacity's clones and its sampler share.
pub(crate) struct Shared {
    places: Arc<Semaphore>,
    state: Mutex<State>,
    told: watch::Sender<usize>,
    /// The process's monitor of how late its work runs.
    monitor: TaskMonitor,
}

struct State {
    pace: Pace,
    /// Places held by work that are taken out when they are given back.
    owed: usize,
    /// Places held now.
    running: usize,
    /// The most held at once since the last second.
    peak: usize,
}

/// A place under a capacity, held by one piece of work. Dropped, it is given back unless the
/// capacity shrank under it meanwhile.
#[must_use = "the place is given back as soon as it is dropped"]
pub struct Place {
    permit: Option<OwnedSemaphorePermit>,
    shared: Arc<Shared>,
}

impl Capacity {
    /// A capacity standing at `pace`, its work's lateness measured by `monitor`.
    pub(crate) fn new(pace: Pace, monitor: TaskMonitor) -> Self {
        let at = pace.capacity();
        let (told, _) = watch::channel(at);
        Self {
            shared: Arc::new(Shared {
                places: Arc::new(Semaphore::new(at)),
                state: Mutex::new(State {
                    pace,
                    owed: 0,
                    running: 0,
                    peak: 0,
                }),
                told,
                monitor,
            }),
        }
    }

    pub(crate) fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// How much of its work the process does at once now.
    pub fn current(&self) -> usize {
        *self.shared.told.borrow()
    }

    /// The places free now.
    pub fn free(&self) -> usize {
        self.shared.places.available_permits()
    }

    /// The most it may reach, when it has a ceiling.
    pub fn ceiling(&self) -> Option<usize> {
        self.shared.state().pace.ceiling()
    }

    /// A place under the capacity, once one is free.
    pub async fn place(&self) -> Place {
        let permit = self
            .shared
            .places
            .clone()
            .acquire_owned()
            .await
            .expect("a capacity's places are never closed");
        let mut state = self.shared.state();
        state.running += 1;
        state.peak = state.peak.max(state.running);
        drop(state);
        Place {
            permit: Some(permit),
            shared: self.shared.clone(),
        }
    }

    /// Told each time the capacity changes, with its new value.
    pub fn changes(&self) -> watch::Receiver<usize> {
        self.shared.told.subscribe()
    }

    /// `work`, its lateness measured: the time it waits to run counts in the process's lateness.
    pub fn instrument<F: Future>(&self, work: F) -> impl Future<Output = F::Output> + use<F> {
        self.shared.monitor.instrument(work)
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("capacity lock")
    }

    /// The capacity after a second that showed `sample`.
    pub(crate) fn apply(&self, sample: &Sample) {
        let mut state = self.state();
        let before = state.pace.capacity();
        state.pace = state.pace.next(sample, state.peak);
        state.peak = state.running;
        let after = state.pace.capacity();
        if after > before {
            let more = after - before;
            let paid = more.min(state.owed);
            state.owed -= paid;
            self.places.add_permits(more - paid);
        } else if after < before {
            let fewer = before - after;
            let taken = self.places.forget_permits(fewer);
            state.owed += fewer - taken;
        }
        drop(state);
        self.told.send_if_modified(|told| {
            let changed = *told != after;
            *told = after;
            changed
        });
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        state.running -= 1;
        if let Some(permit) = self.permit.take()
            && state.owed > 0
        {
            state.owed -= 1;
            permit.forget();
        }
    }
}

impl fmt::Debug for Capacity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Capacity")
            .field("current", &self.current())
            .field("free", &self.free())
            .field("ceiling", &self.ceiling())
            .finish()
    }
}

impl fmt::Debug for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Place").finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "../tests/unit/capacity.rs"]
mod tests;
