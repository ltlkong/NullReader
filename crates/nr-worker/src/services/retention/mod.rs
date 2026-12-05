//! Results are removed `results.keep_days` after their task finished.

use std::time::Duration;

use nr_shared::model::TaskId;
use nr_shared::records::Db;
use nr_shared::retry::Backoff;
use nr_shared::sched;
use nr_shared::storage_key;
use nr_shared::time::Clock;
use tokio_util::sync::CancellationToken;

use super::storage::StorageService;
use crate::records;

const BATCH: i64 = 256;
/// The wait before trying again after a pass failed.
const AGAIN_AFTER: Backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(300));

pub(crate) fn spawn(
    db: Db,
    storage: StorageService,
    keep: Duration,
    clock: Clock,
    shutdown: CancellationToken,
) {
    tokio::spawn(async move {
        sched::repeat(
            clock,
            AGAIN_AFTER,
            shutdown,
            "removing expired results",
            || pass(&db, &storage, keep, &clock),
        )
        .await;
    });
}

/// Remove every task due, and say when the next one is.
async fn pass(
    db: &Db,
    storage: &StorageService,
    keep: Duration,
    clock: &Clock,
) -> anyhow::Result<u64> {
    let keep_ms = keep.as_millis() as u64;
    loop {
        let now = clock.now_ms();
        let due = match records::oldest_finished(db).await? {
            Some(finished) => finished + keep_ms,
            None => return Ok(now + keep_ms),
        };
        if due > now {
            return Ok(due);
        }
        let expired = records::expired(db, now - keep_ms, BATCH).await?;
        let children = records::children(db, &expired).await?;
        let mut objects = 0;
        for id in expired.iter().chain(&children) {
            objects += remove_files(storage, *id).await?;
        }
        // Each with its children's rows.
        let rows = records::delete(db, &expired).await?;
        if rows > 0 {
            let children = children.len();
            tracing::info!(tasks = rows, children, objects, "expired results removed");
        }
    }
}

/// Remove every file task `id` stored, wherever it is now: the number of objects removed.
async fn remove_files(storage: &StorageService, id: TaskId) -> anyhow::Result<usize> {
    storage.delete_under(&storage_key::task_prefix(id)).await
}

#[cfg(test)]
#[path = "../../../tests/unit/services/retention.rs"]
mod tests;
