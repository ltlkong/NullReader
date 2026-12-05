//! Every Postgres call the worker makes on task records
//! ([`nr_shared::records`], pool [`Db`]): migration at start, reads for
//! callers, the sweep of overdue `todo` tasks, and removal of expired results.

use nr_shared::model::{Failure, TaskEnd, TaskId, TaskResult, TaskSpec};
use nr_shared::records::{self, Db, Error, Finish, Listed, StartError, Stored, StoredTask};
use nr_shared::tasks::TaskSnapshot;
use tokio_util::sync::CancellationToken;

/// Its pool of at most `connections` to `url`, once Postgres answers, with the tasks' schema
/// applied ([`records::connect_and_migrate`]).
///
/// # Errors
/// [`StartError`] when `url` is not a Postgres address, or a migration is refused.
pub(crate) async fn connect_and_migrate(
    url: &str,
    connections: u32,
    shutdown: &CancellationToken,
) -> Result<Option<Db>, StartError> {
    records::connect_and_migrate(url, connections, &records::migrator(), shutdown).await
}

/// Task `id` as its row holds it, none without a row ([`records::find`]).
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn find(db: &Db, id: TaskId) -> Result<Option<Stored>, Error> {
    records::find(db, id).await
}

/// Everything task `id`'s row holds, for its detail, none without a row ([`records::find_detail`]).
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn find_detail(db: &Db, id: TaskId) -> Result<Option<StoredTask>, Error> {
    records::find_detail(db, id).await
}

/// At most `limit` tasks made before `before`, newest first ([`records::newest`]).
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn newest(
    db: &Db,
    before: Option<TaskId>,
    limit: i64,
) -> Result<Vec<Listed>, Error> {
    records::newest(db, before, limit).await
}

/// The earliest deadline of a task still `todo` ([`records::earliest_deadline`]).
///
/// # Errors
///
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn earliest_deadline(db: &Db) -> Result<Option<u64>, Error> {
    records::earliest_deadline(db).await
}

/// At most `limit` tasks still `todo` whose deadline is at `before_ms` or
/// before, the earliest first ([`records::unfinished`]).
///
/// # Errors
///
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn unfinished(db: &Db, before_ms: u64, limit: i64) -> Result<Vec<TaskId>, Error> {
    records::unfinished(db, before_ms, limit).await
}

/// Write the task set to end, as `snapshot` holds it, with `result`, finished at `at_ms`.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn finish(
    db: &Db,
    snapshot: &TaskSnapshot,
    result: &TaskResult,
    at_ms: u64,
) -> Result<Finish, Error> {
    records::finish(db, snapshot, result, at_ms).await
}

/// Fail task `id`, whose live data is gone, with `failure`, ended so for why `ended` says, at
/// `at_ms`.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn finish_lost(
    db: &Db,
    id: TaskId,
    failure: &Failure,
    ended: &TaskEnd,
    at_ms: u64,
) -> Result<(Finish, Option<TaskSpec>), Error> {
    records::finish_lost(db, id, failure, ended, at_ms).await
}

/// When the task finished longest ago finished, a crawl's or a map's child apart
/// ([`records::oldest_finished`]).
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn oldest_finished(db: &Db) -> Result<Option<u64>, Error> {
    records::oldest_finished(db).await
}

/// At most `limit` tasks finished before `before_ms`, a crawl's or a map's child apart, oldest
/// first ([`records::expired`]).
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn expired(db: &Db, before_ms: u64, limit: i64) -> Result<Vec<TaskId>, Error> {
    records::expired(db, before_ms, limit).await
}

/// The children of `parents`, finished or not ([`records::children`]).
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn children(db: &Db, parents: &[TaskId]) -> Result<Vec<TaskId>, Error> {
    records::children(db, parents).await
}

/// Remove the finished tasks of `ids`, each with its children.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub(crate) async fn delete(db: &Db, ids: &[TaskId]) -> Result<u64, Error> {
    records::delete(db, ids).await
}
