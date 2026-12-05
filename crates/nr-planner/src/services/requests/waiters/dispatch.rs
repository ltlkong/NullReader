//! The single consumer of this instance's completion channel.

use std::sync::Arc;

use nr_shared::bus::Heard;
use nr_shared::tasks::Tasks;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::Waiters;
use crate::records::Records;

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
