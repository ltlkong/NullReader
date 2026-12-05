//! In-process registry of sync requests waiting for their task's result.

mod dispatch;

use std::sync::Arc;

use dashmap::DashMap;
use nr_shared::model::{TaskId, TaskResult};
use tokio::sync::oneshot;

pub(crate) use dispatch::spawn_dispatcher;

#[derive(Default)]
pub(crate) struct Waiters {
    pending: DashMap<TaskId, oneshot::Sender<TaskResult>>,
}

impl Waiters {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Register interest in a task.
    pub(crate) fn register(self: &Arc<Self>, id: TaskId) -> Waiter {
        let (tx, rx) = oneshot::channel();
        self.pending.insert(id, tx);
        Waiter {
            id,
            rx,
            registry: self.clone(),
        }
    }

    /// Deliver a result.
    pub(crate) fn complete(&self, result: TaskResult) -> bool {
        match self.pending.remove(&result.task_id()) {
            Some((_, tx)) => tx.send(result).is_ok(),
            None => false,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.pending.len()
    }

    /// The tasks waited on now.
    pub(crate) fn pending_ids(&self) -> Vec<TaskId> {
        self.pending.iter().map(|entry| *entry.key()).collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

/// A registered sync request.
pub(crate) struct Waiter {
    id: TaskId,
    rx: oneshot::Receiver<TaskResult>,
    registry: Arc<Waiters>,
}

impl Waiter {
    pub(crate) fn id(&self) -> TaskId {
        self.id
    }

    /// Wait for the result.
    pub(crate) async fn recv(&mut self) -> Option<TaskResult> {
        (&mut self.rx).await.ok()
    }

    /// Wait at most `timeout`.
    pub(crate) async fn wait(mut self, timeout: std::time::Duration) -> Option<TaskResult> {
        tokio::time::timeout(timeout, self.recv())
            .await
            .ok()
            .flatten()
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        // Only remove our own entry; a result already taken left nothing.
        self.registry.pending.remove(&self.id);
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/services/requests/waiters/mod.rs"]
mod tests;
