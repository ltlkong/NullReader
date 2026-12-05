//! A task read for its caller.

mod detail;
mod list;
pub(crate) mod view;

use nr_shared::http::ApiError;
use nr_shared::model::TaskId;
use nr_shared::records::Db;
use nr_shared::records::state::{self, State};
use nr_shared::tasks::Tasks;

use crate::records;

pub(crate) use detail::TaskRecord;

#[derive(Clone)]
pub(crate) struct TaskService {
    db: Db,
    /// The tasks' live data, and where a running task's steps stand in their pools, for its detail.
    tasks: Tasks,
}

impl TaskService {
    pub(crate) fn new(db: Db, tasks: Tasks) -> Self {
        Self { db, tasks }
    }

    /// A task's state, as [`state::of`] reads it from the stores; `None` when it does not exist.
    pub(crate) async fn lookup(&self, id: TaskId) -> Result<Option<State>, ApiError> {
        Ok(state::of(&self.tasks, id, || records::find(&self.db, id)).await?)
    }
}
