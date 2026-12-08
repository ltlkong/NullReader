//! The tasks' records in Postgres as the planner uses them ([`nr_shared::records`], whose pool is
//! [`Db`]).

use async_trait::async_trait;
use futures::StreamExt as _;
use futures::stream::BoxStream;
use nr_shared::model::{TaskId, TaskResult, TaskSpec};
use nr_shared::records::{self, Db, Error, Finish, Stored};
use nr_shared::tasks::TaskSnapshot;
use nr_shared::tasks::cache::StoredPage;

/// What the planner writes and reads of the tasks' records.
#[async_trait]
pub(crate) trait Records: Send + Sync {
    /// Write a new task, `todo` ([`records::insert`]).
    async fn insert(&self, spec: &TaskSpec) -> Result<(), Error>;

    /// Write new tasks, each `todo`, in one statement: none when one is
    /// refused ([`records::insert_all`]).
    async fn insert_all(&self, specs: &[TaskSpec]) -> Result<(), Error>;

    /// Write the task set to end, as `snapshot` holds it, with `result`, finished at `at_ms` (the
    /// planner's clock).
    async fn finish(
        &self,
        snapshot: &TaskSnapshot,
        result: &TaskResult,
        at_ms: u64,
    ) -> Result<Finish, Error>;

    /// The tasks of `ids` Postgres holds finished ([`records::finished`]).
    async fn finished(&self, ids: &[TaskId]) -> Result<Vec<TaskResult>, Error>;

    /// Task `id` as its row holds it, none without a row ([`records::find`]).
    async fn find(&self, id: TaskId) -> Result<Option<Stored>, Error>;

    /// The pages stored under cache key `key` fetched at `since_ms` or after, newest first, read as
    /// they are taken ([`records::stored_pages`]).
    fn stored_pages<'a>(
        &'a self,
        key: &'a str,
        since_ms: u64,
    ) -> BoxStream<'a, Result<StoredPage, Error>>;
}

#[async_trait]
impl Records for Db {
    async fn insert(&self, spec: &TaskSpec) -> Result<(), Error> {
        records::insert(self, spec).await
    }

    async fn insert_all(&self, specs: &[TaskSpec]) -> Result<(), Error> {
        records::insert_all(self, specs).await
    }

    async fn finish(
        &self,
        snapshot: &TaskSnapshot,
        result: &TaskResult,
        at_ms: u64,
    ) -> Result<Finish, Error> {
        records::finish(self, snapshot, result, at_ms).await
    }

    async fn finished(&self, ids: &[TaskId]) -> Result<Vec<TaskResult>, Error> {
        records::finished(self, ids).await
    }

    async fn find(&self, id: TaskId) -> Result<Option<Stored>, Error> {
        records::find(self, id).await
    }

    fn stored_pages<'a>(
        &'a self,
        key: &'a str,
        since_ms: u64,
    ) -> BoxStream<'a, Result<StoredPage, Error>> {
        records::stored_pages(self, key, since_ms).boxed()
    }
}

/// The tasks' records in memory, for the planner's tests.
#[cfg(test)]
#[path = "../../tests/support/records/memory.rs"]
pub(crate) mod memory;
