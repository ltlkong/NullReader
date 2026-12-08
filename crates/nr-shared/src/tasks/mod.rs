//! Task management: one [`Tasks`] API every service calls, over one storage
//! interface ([`TaskStore`]; [`crate::valkey::ValkeyTaskStore`] in use).
//!
//! * Planner: [`Tasks::create`], [`Tasks::answers`], [`Tasks::pick_tasks`],
//!   decides by [`decide`], writes [`Tasks::planned`] or [`Tasks::turn`]
//!   (or, with nothing to write, lets the task go: [`Tasks::release`]),
//!   ends with [`Tasks::end`] (or [`Tasks::deadline_failure`]), writes
//!   Postgres, then [`Tasks::stored`].
//! * Scrapers: [`Tasks::pick_steps`], [`Tasks::follow_cancels`],
//!   [`Tasks::late`], [`Tasks::step_finished`].
//! * Parsers: [`Tasks::pick_parses`], [`Tasks::follow_cancels`],
//!   [`Tasks::parse_finished`].
//! * Worker: [`Tasks::snapshot`], [`Tasks::in_pool`], [`Tasks::run_due`],
//!   the sweep ([`Tasks::abandon`]) and remote sync ([`SYNC_TIMETABLE`]).
//! * Extensions: [`Tasks::ended`], [`Tasks::offer_background`],
//!   [`Tasks::background_result`].
//!
//! **State machine.** Scrapers and parsers only record; the worker only
//! wakes tasks when something is due; the planner alone decides and ends.
//! Every recording write counts an end ([`fields::ENDS`]) and requeues the
//! task. A task is `todo`, then `running` once steps are pooled, then ends
//! once as `success` or `failed`. The plan is just the routes pooled so far,
//! running in parallel. Planner writes are conditional on what it read
//! ([`Counters`]); a refused write requeues the task. A whole success claims
//! the win, stops the other steps and pools the parses in one atomic write.
//! Failures add their traffic and requeue. Steps' leases and the deadline
//! are run from the timetable (`due`): a parse has no lease, the deadline
//! names it when it still runs; a store that falls due requeues an unstored
//! ended task; the sweep ends tasks a crash left.
//!
//! **Parents** (crawl, map, search, batch: [`TaskTypeSpec::Crawl`],
//! [`TaskTypeSpec::Map`], [`TaskTypeSpec::Search`], [`TaskTypeSpec::Batch`]) make child scrape tasks
//! via [`Tasks::turn`]; child ends are recorded in the parent ([`ChildEnd`],
//! [`fields::CHILD_END`]); pacing uses [`Turn::pace`]; open children outlive
//! an ended parent.
//!
//! **Parse tasks** ([`TaskTypeSpec::Parse`]) parse an uploaded file: no address, no route and no
//! step; the write that makes one sets its parses ([`Tasks::create_parsing`]), and it ends as a
//! won scrape does once they are recorded ([`decide::uploaded`]).
//!
//! Live data expires an hour after the deadline. Writes to a gone task do
//! nothing, and each task ends exactly once. Side effects beyond the task
//! (proxy marks, learning, success exits, sessions) are left after the
//! task's write by the first report only ([`TaskStore::leave`]); losing them
//! never changes an outcome.
//!
//! [`ChildEnd`]: crate::model::ChildEnd
//! [`TaskTypeSpec::Crawl`]: crate::model::TaskTypeSpec::Crawl
//! [`TaskTypeSpec::Map`]: crate::model::TaskTypeSpec::Map
//! [`TaskTypeSpec::Search`]: crate::model::TaskTypeSpec::Search
//! [`TaskTypeSpec::Batch`]: crate::model::TaskTypeSpec::Batch
//! [`TaskTypeSpec::Parse`]: crate::model::TaskTypeSpec::Parse

mod background;
pub mod cache;
mod context;
pub mod decide;
mod due;
pub mod ends;
mod items;
#[cfg(test)]
#[path = "../../tests/support/tasks/memory.rs"]
mod memory;
mod pending;
mod planner;
mod producers;
mod snapshot;
mod store;
mod worker;

#[cfg(test)]
#[path = "../../tests/support/tasks/scenarios.rs"]
mod scenarios;
#[cfg(test)]
#[path = "../../tests/unit/tasks/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/live/tasks/mod.rs"]
mod live;

use std::sync::Arc;

pub use cache::cache_key;
pub use context::{ContextError, StepStart, TaskContext};
pub use due::entries as due_entries;
pub use due::{
    KEPT_PAST_DEADLINE_MS, REPORT_MARGIN_MS, STORE_WITHIN_MS, SYNC_TIMETABLE, SyncDue, TIMETABLE,
    TaskDue, UNFINISHED_AFTER_MS, lease_end,
};
pub use items::{ParseOffer, StepOffer, UPLOAD_STEP, item_id, picked_parse, picked_step};
#[cfg(test)]
pub use memory::{MemoryState, MemoryTask, MemoryTaskStore};
pub use snapshot::{Counters, Parse, TaskSnapshot, counter, fields, given_up_steps, snapshot_of};
pub(crate) use snapshot::{json, status_of};
pub use store::{
    ByPlace, End, Ending, ExitUse, GiveUp, LiveTask, Once, ParseEnd, PickedParse, PickedStep,
    PickedTask, PlanWrite, StepItem, Stored, TaskStore, Traces, Turn, Win, WinDone,
};
pub use worker::Abandoned;

use crate::model::{LiveState, ScraperKind, TaskId, TaskResult, TaskSpec};
use crate::stores::BusError;
use crate::time::Clock;

/// The bytes a page may send and receive through exits, and the largest file uploaded to be parsed
/// ([`crate::api::UPLOAD_LIMIT_BYTES`], the one number of both).
pub const TRAFFIC_LIMIT_BYTES: u64 = crate::api::UPLOAD_LIMIT_BYTES as u64;

/// The bytes task `spec`, having used `used`, may still send and receive through the exits.
pub fn traffic_left(spec: &TaskSpec, used: u64) -> u64 {
    spec.traffic_limit_bytes.saturating_sub(used)
}

/// Task management: everything that creates, plans, picks, reports, ends, stores and wipes a task,
/// over the store that keeps it.
#[derive(Clone)]
pub struct Tasks {
    backend: Arc<dyn TaskStore>,
    /// What picking reads the time by.
    clock: Clock,
}

impl std::fmt::Debug for Tasks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tasks")
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}

impl Tasks {
    /// Task management over `backend`, reading the time by `clock`.
    pub fn new(backend: Arc<dyn TaskStore>, clock: Clock) -> Self {
        Self { backend, clock }
    }

    /// The clock the process reads the time by ([`crate::stores::Stores`]).
    pub fn clock(&self) -> Clock {
        self.clock
    }

    /// Where the task stands in its live data, or `None` once it is gone.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached, or a status it holds is no live state.
    pub async fn status(&self, id: TaskId) -> Result<Option<LiveState>, BusError> {
        Ok(self.backend.statuses(&[id]).await?.pop().flatten())
    }

    /// Where each of `ids` stands in its live data, in their order, in one read.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached, or a status it holds is no live state.
    pub async fn statuses(&self, ids: &[TaskId]) -> Result<Vec<Option<LiveState>>, BusError> {
        self.backend.statuses(ids).await
    }

    /// Everything the task has accumulated, or `None` once it is gone.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached, or what it holds of the task does not decode.
    pub async fn snapshot(&self, id: TaskId) -> Result<Option<TaskSnapshot>, BusError> {
        self.backend.snapshot(id).await
    }
}

/// Said once a task is set to end with `result`.
fn ended_log(result: &TaskResult) {
    let task_id = result.task_id();
    match result.failure() {
        None => {
            tracing::info!(%task_id, kind = result.scraper().map(ScraperKind::as_str), total_ms = result.total_ms(), "task succeeded");
        }
        Some((failure, ended)) => {
            tracing::info!(%task_id, reason = failure.reason.as_str(), ?ended, message = %failure.message, "task failed");
        }
    }
}
