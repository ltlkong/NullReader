//! The remote sync timetable (`nr:sched:sync`, [`nr_shared::tasks::SYNC_TIMETABLE`]), run by
//! [`sched::run`].

use std::sync::Arc;

use futures::TryStreamExt;
use nr_shared::sched::{self, Failed, TimetableStore};
use nr_shared::storage_key;
use nr_shared::tasks::SyncDue;
use nr_shared::time::Clock;
use object_store::path::Path;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use super::StorageService;

/// How many objects are moved at once, of every entry run together.
const COPY_CONCURRENCY: usize = 8;

/// Run the remote sync's timetable, `timetable`, until `shutdown`.
pub(crate) fn spawn_sync(
    timetable: Arc<dyn TimetableStore>,
    storage: StorageService,
    clock: Clock,
    shutdown: CancellationToken,
) {
    if storage.storages().remote_id().is_none() {
        tracing::info!("no remote store configured; objects stay in local staging");
    }
    let moves = Arc::new(Semaphore::new(COPY_CONCURRENCY));
    tokio::spawn(sched::run(
        timetable,
        clock,
        Vec::new(),
        shutdown,
        move |due: SyncDue, _now_ms| {
            let (storage, moves) = (storage.clone(), moves.clone());
            async move {
                let moved = sync_task(&storage, &moves, &due).await?;
                tracing::debug!(task_id = %due.task, moved, "a task's files moved to the remote store");
                Ok::<_, Failed>(())
            }
        },
    ));
}

/// Move every object of the task `due` names from the local stores to the remote store, at most as
/// many at once as `moves` lets.
pub(super) async fn sync_task(
    storage: &StorageService,
    moves: &Semaphore,
    due: &SyncDue,
) -> Result<usize, Failed> {
    let Some(remote) = storage.storages().remote_id() else {
        return Ok(0);
    };
    let prefix = storage_key::task_prefix(due.task);
    let moving = async {
        let mut moved = 0;
        for local in storage.storages().local_ids() {
            for key in staged_under(storage, local, &prefix).await? {
                let _moving = moves.acquire().await?;
                move_one(storage, local, remote, &key).await?;
                moved += 1;
            }
        }
        anyhow::Ok(moved)
    };
    moving.await.map_err(super::failed)
}

/// The objects staged on `local` under `prefix`.
async fn staged_under(
    storage: &StorageService,
    local: &str,
    prefix: &str,
) -> anyhow::Result<Vec<String>> {
    let store = storage
        .storages()
        .get(local)
        .ok_or_else(|| anyhow::anyhow!("unknown store {local}"))?;
    let prefix = Path::from(prefix.trim_end_matches('/'));
    Ok(store
        .list(Some(&prefix))
        .map_ok(|meta| meta.location.to_string())
        .try_collect()
        .await?)
}

/// Move one object from `local` to `remote`.
pub(super) async fn move_one(
    storage: &StorageService,
    local: &str,
    remote: &str,
    key: &str,
) -> anyhow::Result<()> {
    let path = Path::from(key);
    // Copy first, delete after: a reader finds the object on one of the two stores at every moment.
    match storage.copy(&path, local, remote).await {
        Ok(()) => storage.delete_from(key, local).await,
        Err(err)
            if err
                .downcast_ref::<object_store::Error>()
                .is_some_and(|e| matches!(e, object_store::Error::NotFound { .. })) =>
        {
            Ok(())
        }
        Err(err) => Err(err),
    }
}
