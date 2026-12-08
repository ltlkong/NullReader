//! Results are removed `results.keep_days` after their task finished: a root task's row with its
//! children's, and their files. A task's files go with its own row, but that a task served from a
//! stored page delivers the files of the task it was served from (cache.md): those are kept while a
//! kept row names that task, and removed with the last row that delivers them, never copied.

use std::collections::{BTreeSet, HashSet};
use std::time::Duration;

use nr_shared::model::TaskId;
use nr_shared::records::{self, Db};
use nr_shared::retry::{self, Backoff};
use nr_shared::time::Clock;
use tokio_util::sync::CancellationToken;

use super::storage::StorageService;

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
        retry::repeat(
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
        let ending: Vec<TaskId> = expired.iter().chain(&children).copied().collect();
        let mut objects = 0;
        for owner in files_gone(db, &ending).await? {
            objects += remove_files(storage, owner).await?;
        }
        // Each with its children's rows.
        let rows = records::delete(db, &expired).await?;
        if rows > 0 {
            let children = children.len();
            tracing::info!(tasks = rows, children, objects, "expired results removed");
        }
    }
}

/// Whose files go with the rows of `ending` (roots with their children): each of theirs and each
/// task one of them was served from, but those a row kept beside them still delivers: the owner's
/// own, or one served from it.
async fn files_gone(db: &Db, ending: &[TaskId]) -> anyhow::Result<Vec<TaskId>> {
    let mut owners: BTreeSet<TaskId> = ending.iter().copied().collect();
    for (_, from) in records::served_from(db, ending).await? {
        owners.insert(from);
    }
    let ending_set: HashSet<TaskId> = ending.iter().copied().collect();
    let beside: Vec<TaskId> = owners
        .iter()
        .filter(|owner| !ending_set.contains(owner))
        .copied()
        .collect();
    // An owner whose own row is kept: its files go with it.
    let kept: HashSet<TaskId> = records::kept(db, &beside).await?.into_iter().collect();
    // An owner a kept row was served from: its files go with the last such row.
    let all: Vec<TaskId> = owners.iter().copied().collect();
    let served: HashSet<TaskId> = records::served(db, &all, ending)
        .await?
        .into_iter()
        .collect();
    Ok(owners
        .into_iter()
        .filter(|owner| !kept.contains(owner) && !served.contains(owner))
        .collect())
}

/// Remove every file task `id` stored, wherever it is now: the number of objects removed.
async fn remove_files(storage: &StorageService, id: TaskId) -> anyhow::Result<usize> {
    storage
        .delete_under(&nr_shared::storage::key::task_prefix(id))
        .await
}

#[cfg(test)]
#[path = "../../../tests/unit/services/retention/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/live/services/retention/mod.rs"]
mod live;
