//! A task's state as its client sees it (the API's `status`), read when a sync wait ran out, a task
//! is asked for (`GET /v1/tasks/{id}`), listed (`GET /v1/tasks`) or detailed.

use std::future::Future;

use super::Stored;
use crate::bus::BusError;
use crate::model::{Ended, LiveState, TaskId, TaskResult, TaskStatus};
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

/// Valkey first: a task that is made or runs there is answered from it
/// alone ([`status`]). Postgres is read only when Valkey has it set to end
/// or no longer has it, by `find` (the task's row, [`super::find`]):
/// finished there, it is the answer; held as `todo`, it is open, as
/// [`status`] says. No row: no such task (`None`), since its row is
/// written before anything of it is in Valkey. When Valkey cannot be read,
/// Postgres still answers a finished task; an open one is the error.
///
/// # Errors
///
/// [`Error::Records`] when the row cannot be read; [`Error::Store`] when
/// Valkey cannot be read and the task is not finished in Postgres.
pub async fn of<F, Fut>(tasks: &Tasks, id: TaskId, find: F) -> Result<Option<State>, Error>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Option<Stored>, super::Error>>,
{
    let live = match tasks.status(id).await {
        Ok(Some(live @ (LiveState::Todo | LiveState::Running))) => {
            return Ok(Some(State::Open(status(None, Some(live)))));
        }
        live => live,
    };
    Ok(match (find().await.map_err(Error::Records)?, live) {
        (Some(Stored::Finished(result)), _) => Some(State::Finished(result)),
        (_, Err(err)) => return Err(Error::Store(err)),
        (Some(Stored::Todo), Ok(live)) => Some(State::Open(status(None, live))),
        (None, Ok(Some(live))) => Some(State::Open(status(None, Some(live)))),
        (None, Ok(None)) => None,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/records/state.rs"]
mod tests;
