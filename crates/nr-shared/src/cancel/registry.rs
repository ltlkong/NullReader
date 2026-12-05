use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use dashmap::DashMap;
use tokio_util::sync::CancellationToken;

use super::CancelSignal;
use crate::machine::Capacity;
use crate::model::{StepId, TaskId};
use crate::registry::Changes;

/// One registration: its step, a number of its own and its token.
type Entry = (StepId, u64, CancellationToken);

/// In-process index of the steps this instance is currently working on.
#[derive(Debug, Clone, Default)]
pub struct CancelRegistry {
    active: Arc<DashMap<TaskId, Vec<Entry>>>,
    next: Arc<AtomicU64>,
    /// Entries held.
    count: Arc<AtomicUsize>,
    /// Told when the entries held reach `room`, or fall below it again.
    changes: Changes,
    /// The steps the instance runs at once, as its load moves them; none: it tells no one.
    room: Option<Capacity>,
}

impl CancelRegistry {
    /// An empty registry that tells no one how full it is.
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry that tells `changes` when the steps in progress fill the instance's `room` and
    /// when they leave room again.
    pub fn telling(changes: Changes, room: Capacity) -> Self {
        Self {
            changes,
            room: Some(room),
            ..Self::default()
        }
    }

    /// Whether `count` steps in progress fill the room exactly.
    fn fills(&self, count: usize) -> bool {
        self.room
            .as_ref()
            .is_some_and(|room| count == room.current())
    }

    /// Start tracking a step.
    pub fn register(&self, task_id: TaskId, step_id: StepId) -> CancelGuard {
        let token = CancellationToken::new();
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.active
            .entry(task_id)
            .or_default()
            .push((step_id, id, token.clone()));
        if self.fills(self.count.fetch_add(1, Ordering::Relaxed) + 1) {
            self.changes.changed();
        }
        CancelGuard {
            registry: self.clone(),
            task_id,
            id,
            token,
        }
    }

    /// Fire the token of every registration of the signal's step.
    pub fn cancel(&self, signal: CancelSignal) {
        if let Some(steps) = self.active.get(&signal.task_id) {
            for (step, _, token) in steps.iter() {
                if *step == signal.step_id {
                    token.cancel();
                }
            }
        }
    }

    /// The steps this instance is tracking now, each once, as signals that would cancel it.
    pub fn running(&self) -> Vec<CancelSignal> {
        let mut running = Vec::new();
        for entry in self.active.iter() {
            let mut steps: Vec<StepId> = entry.value().iter().map(|(step, _, _)| *step).collect();
            steps.sort_unstable();
            steps.dedup();
            running.extend(steps.into_iter().map(|step_id| CancelSignal {
                task_id: *entry.key(),
                step_id,
            }));
        }
        running
    }

    /// How many steps this instance is tracking now.
    pub fn active_steps(&self) -> usize {
        self.count.load(Ordering::Relaxed)
    }

    /// Several holders may register the same (task, step); each guard removes the entry it made.
    fn release(&self, task_id: TaskId, id: u64) {
        if let Some(mut steps) = self.active.get_mut(&task_id)
            && let Some(pos) = steps.iter().position(|(_, own, _)| *own == id)
        {
            steps.swap_remove(pos);
            if self.fills(self.count.fetch_sub(1, Ordering::Relaxed)) {
                self.changes.changed();
            }
        }
        self.active.remove_if(&task_id, |_, steps| steps.is_empty());
    }
}

/// A step's registration: holds its token and stops tracking the step when dropped.
#[derive(Debug)]
pub struct CancelGuard {
    registry: CancelRegistry,
    task_id: TaskId,
    id: u64,
    token: CancellationToken,
}

impl CancelGuard {
    /// The token that fires when the step is cancelled.
    pub fn token(&self) -> &CancellationToken {
        &self.token
    }
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        self.registry.release(self.task_id, self.id);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/cancel/registry.rs"]
mod tests;
