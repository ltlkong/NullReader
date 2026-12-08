//! In-process registry of sync requests waiting for their task's result, and the single consumer
//! of this instance's completion channel ([`spawn_dispatcher`]).

use std::sync::Arc;

use dashmap::DashMap;
use nr_shared::model::{TaskId, TaskResult};
use nr_shared::stores::Heard;
use nr_shared::tasks::Tasks;
use nr_shared::time::Clock;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::records::Records;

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

    /// Wait until `clock` reads `until_ms` at the latest.
    pub(crate) async fn wait(mut self, clock: &Clock, until_ms: u64) -> Option<TaskResult> {
        tokio::select! {
            result = self.recv() => result,
            () = clock.sleep_until_ms(until_ms) => None,
        }
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        // Only remove our own entry; a result already taken left nothing.
        self.registry.pending.remove(&self.id);
    }
}

/// Hear the answers to this instance's sync requests and route them to waiters until shutdown.
pub(crate) fn spawn_dispatcher(
    tasks: &Tasks,
    records: Arc<dyn Records>,
    instance: &str,
    waiters: Arc<Waiters>,
    shutdown: CancellationToken,
) -> JoinHandle<()> {
    let mut rx = tasks.answers(instance, shutdown);
    tokio::spawn(async move {
        let mut first = true;
        while let Some(heard) = rx.recv().await {
            match heard {
                Heard::Change(result) => {
                    let id = result.task_id();
                    if !waiters.complete(result) {
                        tracing::debug!(task_id = %id, "result without a waiter");
                    }
                }
                // Nothing can have been missed before the first one.
                Heard::Subscribed if first => first = false,
                Heard::Subscribed => {
                    let waiters = waiters.clone();
                    let records = records.clone();
                    tokio::spawn(async move { recheck(records.as_ref(), &waiters).await });
                }
                // What it misses until it is subscribed again is made up for then.
                Heard::Lost => {}
            }
        }
    })
}

/// Answer every pending wait whose task Postgres holds finished, all read in one query.
async fn recheck(records: &dyn Records, waiters: &Waiters) {
    let pending = waiters.pending_ids();
    if pending.is_empty() {
        return;
    }
    match records.finished(&pending).await {
        Ok(results) => {
            let answered: usize = results
                .into_iter()
                .map(|result| usize::from(waiters.complete(result)))
                .sum();
            if answered > 0 {
                tracing::info!(
                    answered,
                    "waits answered from Postgres after the reply subscription was made again"
                );
            }
        }
        Err(err) => {
            tracing::warn!(pending = pending.len(), error = %nr_shared::error::chain(&err), "the pending waits were not checked against Postgres");
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/requests/waiters.rs"]
mod tests;
