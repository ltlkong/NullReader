//! The task timetable ([`TIMETABLE`], [`crate::sched::TimetableStore`]).

use serde::{Deserialize, Serialize};

use crate::model::{Plan, StepId, TaskId, TaskSpec, TaskTypeSpec};

/// The name of the tasks' timetable.
pub const TIMETABLE: &str = "task";

/// How long past a step's or a parse's deadline its scraper or parser has to get its report to the
/// task (a step's lease, [`TaskDue::ScrapeLease`], ends then).
pub const REPORT_MARGIN_MS: u64 = 2_000;

/// How long a planner has to store a task it set to end in Postgres before the task is offered to
/// the planners again.
pub const STORE_WITHIN_MS: u64 = 30_000;

/// How long a task's live data outlives its deadline, for every task type.
pub const KEPT_PAST_DEADLINE_MS: u64 = 3_600_000;

/// How long past its deadline a task may stay unfinished in Postgres before the worker's sweep ends
/// it: a crash left it.
pub const UNFINISHED_AFTER_MS: u64 = 180_000;

// A task set to end that its planner did not store is offered to the planners again before the
// sweep takes it for unfinished; and the sweep finds what the live data still holds of it.
const _: () = assert!(2 * STORE_WITHIN_MS < UNFINISHED_AFTER_MS);
const _: () = assert!(UNFINISHED_AFTER_MS < KEPT_PAST_DEADLINE_MS);

/// One entry of the timetable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "due", rename_all = "snake_case")]
pub enum TaskDue {
    /// The task's own deadline.
    Deadline {
        /// The task.
        task: TaskId,
    },
    /// The end of a step's lease: its deadline plus the report margin.
    ScrapeLease {
        /// The step's task.
        task: TaskId,
        /// The step.
        step: StepId,
    },
    /// The store in Postgres of a task set to end.
    Store {
        /// The task.
        task: TaskId,
    },
    /// A crawl's next child, which its robots.txt's `Crawl-delay` held back.
    Pace {
        /// The crawl.
        task: TaskId,
    },
}

impl TaskDue {
    /// The task the entry is for.
    pub fn task(&self) -> TaskId {
        match self {
            TaskDue::Deadline { task }
            | TaskDue::ScrapeLease { task, .. }
            | TaskDue::Store { task }
            | TaskDue::Pace { task } => *task,
        }
    }

    /// The entry as it is kept in the sorted set.
    pub fn member(&self) -> String {
        serde_json::to_string(self).expect("a task's timetable entry serializes")
    }
}

/// When the time a step's or a parse's report has to reach its task ends, its deadline at
/// `deadline_at_ms`.
pub fn lease_end(deadline_at_ms: u64) -> u64 {
    deadline_at_ms.saturating_add(REPORT_MARGIN_MS)
}

/// Every entry task `spec` can have.
pub fn entries(spec: &TaskSpec, plan: Option<&Plan>) -> Vec<TaskDue> {
    let task = spec.id;
    let mut entries = vec![TaskDue::Deadline { task }, TaskDue::Store { task }];
    if matches!(spec.type_spec, TaskTypeSpec::Crawl(_)) {
        entries.push(TaskDue::Pace { task });
    }
    for step in plan.iter().flat_map(|p| &p.steps) {
        entries.push(TaskDue::ScrapeLease {
            task,
            step: step.id,
        });
    }
    entries
}

/// The name of the remote sync's timetable.
pub const SYNC_TIMETABLE: &str = "sync";

/// An entry of the remote sync's timetable ([`SYNC_TIMETABLE`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncDue {
    /// The task.
    pub task: TaskId,
}

impl SyncDue {
    /// The entry of task `spec`.
    pub fn of(spec: &TaskSpec) -> Self {
        Self { task: spec.id }
    }

    /// The entry as it is kept in the sorted set.
    pub fn member(&self) -> String {
        serde_json::to_string(self).expect("a sync's timetable entry serializes")
    }
}

#[cfg(test)]
#[path = "../../tests/unit/tasks/due.rs"]
mod tests;
