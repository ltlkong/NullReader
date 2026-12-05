//! The task timetable ([`TIMETABLE`], [`crate::sched::TimetableStore`]).

use serde::{Deserialize, Serialize};

use super::store::Parse;
use crate::model::{Plan, StepId, TaskId, TaskSpec, TaskTypeSpec};

/// The name of the tasks' timetable.
pub const TIMETABLE: &str = "task";

/// How long past a step's or a parse's deadline its scraper or parser has to get its report to the
/// task.
pub const REPORT_MARGIN_MS: u64 = 2_000;

/// How long a planner has to store a task it set to end in Postgres before the task is offered to
/// the planners again.
pub const STORE_WITHIN_MS: u64 = 30_000;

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
    /// The end of a parse's lease: its deadline plus the report margin.
    ParseLease {
        /// The parse's task.
        task: TaskId,
        /// The step whose document it parses.
        step: StepId,
        /// Its parser type.
        parser: String,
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
            | TaskDue::ParseLease { task, .. }
            | TaskDue::Store { task }
            | TaskDue::Pace { task } => *task,
        }
    }

    /// The entry as it is kept in the sorted set.
    pub fn member(&self) -> String {
        serde_json::to_string(self).expect("a task's timetable entry serializes")
    }
}

/// When a step's or a parse's lease ends.
pub fn lease_end(deadline_at_ms: u64) -> u64 {
    deadline_at_ms.saturating_add(REPORT_MARGIN_MS)
}

/// Every entry task `spec` can have.
pub fn entries(spec: &TaskSpec, plan: Option<&Plan>, parses: &[Parse]) -> Vec<TaskDue> {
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
    for parse in parses {
        entries.push(TaskDue::ParseLease {
            task,
            step: parse.spec.step_id,
            parser: parse.spec.parser.clone(),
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
