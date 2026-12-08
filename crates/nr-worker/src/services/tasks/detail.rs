//! Everything known about a task, for its detail view.

use nr_shared::api::Source;
use nr_shared::http::ApiError;
use nr_shared::model::{
    GivenUpStep, ParseRecord, Plan, StepId, StepRecord, TaskId, TaskResult, TaskSpec, TaskStatus,
};
use nr_shared::pool::ItemState;
use nr_shared::records::state::{self, Read};
use nr_shared::records::{Stored, StoredTask};
use nr_shared::tasks::TaskSnapshot;

use super::TaskService;

/// A task as one record, whichever store it was read from.
#[derive(Debug, Clone)]
pub(crate) struct TaskRecord {
    pub source: Source,
    pub status: TaskStatus,
    pub spec: TaskSpec,
    pub plan: Option<Plan>,
    /// The record of every step that reported, by step id.
    pub attempts: Vec<StepRecord>,
    /// Every step given up without a record, by step id.
    pub given_up: Vec<GivenUpStep>,
    /// The record of every parse the winning step set that has one, by step and parser type.
    pub parses: Vec<ParseRecord>,
    /// Present once the task finished: once Postgres holds its end.
    pub result: Option<TaskResult>,
    /// When the finish write to Postgres happened.
    pub finished_at_ms: Option<u64>,
    /// Live only: the offered steps without a record, and where each stands in its pool (or why
    /// that is unknown).
    pub in_pool: Vec<(StepId, Result<ItemState, String>)>,
}

impl TaskRecord {
    /// The record of a task's live data, its status by the one rule
    /// ([`state::status`]): a task is finished only once Postgres
    /// holds its end, so a result Valkey holds is not shown. Live data
    /// that holds no status does not say where the task stands: it is an
    /// error, not shown as `todo`.
    pub(crate) fn live(
        snapshot: TaskSnapshot,
        in_pool: Vec<(StepId, Result<ItemState, String>)>,
    ) -> Result<Self, ApiError> {
        let status = if let Some(live) = snapshot.status {
            state::status(None, Some(live))
        } else {
            let id = snapshot.spec.id;
            tracing::error!(
                task_id = %id,
                "the task's live data holds no status: its detail is not answered"
            );
            return Err(ApiError::internal("the task's live data holds no status").for_task(id));
        };
        let parses = snapshot
            .parses
            .into_iter()
            .filter_map(|parse| parse.record)
            .collect();
        Ok(Self {
            source: Source::Live,
            status,
            spec: snapshot.spec,
            plan: snapshot.plan,
            attempts: snapshot.attempts,
            given_up: snapshot.given_up,
            parses,
            result: None,
            finished_at_ms: None,
            in_pool,
        })
    }

    /// The record of a task's row, when Valkey holds no live data of it
    /// or its row is finished; its status by the one rule
    /// ([`state::status`]): a row held as `todo` that Valkey no
    /// longer has is a task lost, `running` until the sweep of unfinished
    /// tasks ends it.
    pub(crate) fn stored(row: StoredTask) -> Self {
        let (status, result) = match row.state {
            Stored::Todo => (state::status(None, None), None),
            Stored::Finished(result) => (state::status(Some(result.status()), None), Some(*result)),
        };
        Self {
            source: Source::Stored,
            status,
            spec: row.spec,
            plan: row.plan,
            attempts: row.attempts,
            given_up: row.given_up,
            parses: row.parses,
            result,
            finished_at_ms: row.finished_at_ms,
            in_pool: Vec::new(),
        }
    }
}

impl TaskService {
    /// The task's record, read where the one rule says ([`state::read`]), or `None` if there is no
    /// such task.
    pub(crate) async fn detail(&self, id: TaskId) -> Result<Option<TaskRecord>, ApiError> {
        let open = |snapshot: &TaskSnapshot| snapshot.result.is_none();
        let finished = |row: &StoredTask| matches!(row.state, Stored::Finished(_));
        let read = state::read(
            self.tasks.snapshot(id).await,
            open,
            || nr_shared::records::find_detail(&self.db, id),
            finished,
        )
        .await?;
        match read {
            Some(Read::Live(snapshot)) => {
                let in_pool = self.tasks.in_pool(id, &snapshot).await;
                TaskRecord::live(snapshot, in_pool).map(Some)
            }
            Some(Read::Stored(row)) => Ok(Some(TaskRecord::stored(row))),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/tasks/detail.rs"]
mod tests;
