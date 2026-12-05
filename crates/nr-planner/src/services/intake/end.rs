//! Ending a task (planner only):
//!
//! 1. Set it to end in Valkey with its result, cancelling open steps and
//!    parses and scheduling its store ([`Tasks::end`]); conditional on the
//!    pick's read. Planning hears a new end once and measures its parse
//!    times ([`super::PlanSource::ended`]).
//! 2. Write it to Postgres in one statement that reads back the row; already
//!    finished tasks are not rewritten ([`crate::records::Records::finish`]).
//! 3. Answer the caller from Postgres ([`Finish::answer`]) and, in one write
//!    ([`Tasks::stored`]), wipe live data, pool item and timetable entries,
//!    schedule the remote sync and announce the end.
//!
//! A failed step is retried a few times, then the task is left claimed
//! ([`Handled::Left`]) until its store falls due
//! ([`nr_shared::tasks::STORE_WITHIN_MS`]). Postgres sees each task exactly
//! twice: at creation and here (or in the worker's sweep).

use std::time::Duration;

use nr_shared::error::chain;
use nr_shared::model::{Plan, TaskResult};
use nr_shared::pool::Handled;
use nr_shared::records::Finish;
use nr_shared::retry::{self, Backoff, Bound};
use nr_shared::tasks::{Ending, TaskSnapshot};

use tracing::Instrument;

use super::Intake;

/// The tries of an end within one pick, and the waits between them.
const TRIES: u32 = 3;
const AGAIN_AFTER: Backoff = Backoff::new(Duration::from_millis(200), Duration::from_secs(1));

impl Intake {
    /// End the task read as `read` with `result`: set it to end, write it and store it.
    pub(super) async fn end(&self, read: &TaskSnapshot, result: &TaskResult) -> Handled {
        self.end_with(read, None, result).await
    }

    /// As [`Intake::end`], a closed parent's `plan` kept in the write that sets it to end.
    pub(super) async fn close(
        &self,
        read: &TaskSnapshot,
        plan: &Plan,
        result: &TaskResult,
    ) -> Handled {
        self.end_with(read, Some(plan), result).await
    }

    async fn end_with(
        &self,
        read: &TaskSnapshot,
        plan: Option<&Plan>,
        result: &TaskResult,
    ) -> Handled {
        let task_id = read.spec.id;
        let span = tracing::error_span!("end", %task_id);
        let ended = retry::until(AGAIN_AFTER, Bound::Tries(TRIES), "ending the task", || {
            self.ending(read, plan, result)
        })
        .instrument(span)
        .await;
        ended.unwrap_or_else(|err| {
            tracing::error!(%task_id, error = %chain(&*err), "ending the task failed; left to be offered again when its store is due");
            Handled::Left
        })
    }

    /// One try of [`Intake::end`].
    async fn ending(
        &self,
        read: &TaskSnapshot,
        plan: Option<&Plan>,
        result: &TaskResult,
    ) -> anyhow::Result<Handled> {
        let now = self.tasks.clock().now_ms();
        let snapshot = match self.tasks.end(read, plan, result, now).await? {
            // Set to end by this call: heard once, what its parses took.
            Ending::Ended {
                now: set_now,
                snapshot,
            } => {
                if set_now {
                    self.planner.ended(&snapshot);
                }
                snapshot
            }
            // Gone: nothing to end.
            Ending::Gone | Ending::Refused => return Ok(Handled::Removed),
        };
        // Its own result: this one, or the one it was set to end with before.
        let result = snapshot.result.as_ref().unwrap_or(result);
        let finish = self.records.finish(&snapshot, result, now).await?;
        if matches!(finish, Finish::Before(_)) {
            tracing::debug!(task_id = %result.task_id(), "already finished in Postgres; answering with what it holds");
        }
        // A task with no row is answered with that failure, ours, as the sweep answers it.
        let held = finish.answer(result);
        self.tasks
            .stored(&snapshot.spec, Some(&snapshot), &held)
            .await?;
        Ok(Handled::Removed)
    }
}
