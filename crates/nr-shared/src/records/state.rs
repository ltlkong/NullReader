//! A task's state as its client sees it (the API's `status`), read when a sync wait ran out, a task
//! is asked for (`GET /v1/tasks/{id}`), listed (`GET /v1/tasks`) or detailed.

use std::future::Future;

use super::Stored;
use crate::model::{Ended, LiveState, TaskId, TaskResult, TaskStatus};
use crate::stores::BusError;
use crate::tasks::Tasks;

/// Where a task stands from the client's point of view.
#[derive(Debug)]
pub enum State {
    /// Finished, with its result.
    Finished(Box<TaskResult>),
    /// Not finished: `todo` or `running` ([`status`]).
    Open(TaskStatus),
}

/// Why a task's state could not be read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The task store (Valkey) could not be read.
    #[error("the task store")]
    Store(#[source] BusError),
    /// The task's row (Postgres) could not be read.
    #[error("the task's record")]
    Records(#[source] super::Error),
}

/// What a client sees of a task with a row: finished only once Postgres
/// holds its end (`ended`); otherwise `todo` while Valkey holds it untouched,
/// and `running` once steps or children are set, it is ending, or it is lost
/// (the sweep will end it).
pub fn status(ended: Option<Ended>, live: Option<LiveState>) -> TaskStatus {
    match (ended, live) {
        (Some(ended), _) => ended.into(),
        (None, Some(LiveState::Todo)) => TaskStatus::Todo,
        (None, Some(LiveState::Running | LiveState::Ending) | None) => TaskStatus::Running,
    }
}

/// Where a task is answered from, by the one rule ([`read`]): what Valkey holds of it (`L`), or
/// its row (`S`).
#[derive(Debug)]
pub enum Read<L, S> {
    /// Valkey's.
    Live(L),
    /// Its row's.
    Stored(S),
}

/// The one rule of where a task is read from, whatever is read of it. Valkey first: a task Valkey
/// holds `open` (made or running, not set to end) is answered from `live` alone. Postgres is read
/// only when Valkey has it set to end or no longer has it, by `find`: a row `finished` there is
/// the answer; else what Valkey still holds of it, else its open row. No row and nothing in
/// Valkey: no such task (`None`), since its row is written before anything of it is in Valkey.
/// When Valkey could not be read (`live` the error), Postgres still answers a finished task; an
/// open one is the error.
///
/// # Errors
///
/// [`Error::Records`] when the row cannot be read; [`Error::Store`] when Valkey could not be read
/// and the task is not finished in Postgres.
pub async fn read<L, S, F, Fut>(
    live: Result<Option<L>, BusError>,
    open: impl FnOnce(&L) -> bool,
    find: F,
    finished: impl FnOnce(&S) -> bool,
) -> Result<Option<Read<L, S>>, Error>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Option<S>, super::Error>>,
{
    let live = match live {
        Ok(Some(live)) if open(&live) => return Ok(Some(Read::Live(live))),
        live => live,
    };
    Ok(match (find().await.map_err(Error::Records)?, live) {
        (Some(row), _) if finished(&row) => Some(Read::Stored(row)),
        (_, Err(err)) => return Err(Error::Store(err)),
        (_, Ok(Some(live))) => Some(Read::Live(live)),
        (row, Ok(None)) => row.map(Read::Stored),
    })
}

/// A task's state, as [`read`] answers it from Valkey's status and the row `find` reads
/// ([`super::find`]), its status by [`status`].
///
/// # Errors
///
/// As [`read`]'s.
pub async fn of<F, Fut>(tasks: &Tasks, id: TaskId, find: F) -> Result<Option<State>, Error>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Option<Stored>, super::Error>>,
{
    let open = |live: &LiveState| matches!(live, LiveState::Todo | LiveState::Running);
    let finished = |row: &Stored| matches!(row, Stored::Finished(_));
    Ok(read(tasks.status(id).await, open, find, finished)
        .await?
        .map(|read| match read {
            Read::Live(live) => State::Open(status(None, Some(live))),
            Read::Stored(Stored::Finished(result)) => State::Finished(result),
            Read::Stored(Stored::Todo) => State::Open(status(None, None)),
        }))
}

#[cfg(test)]
#[path = "../../tests/unit/records/state.rs"]
mod tests;
