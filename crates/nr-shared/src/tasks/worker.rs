//! What the worker does with a task: runs the entries of the tasks' timetable that fall due, and
//! sweeps the tasks a crash left.

use super::{
    ByPlace, End, Ending, GiveUp, Once, StepItem, TaskDue, TaskSnapshot, Tasks,
    UNFINISHED_AFTER_MS, decide, ended_log, item_id,
};
use crate::model::{
    Failure, FailureReason, ScraperKind, Step, StepId, TaskEnd, TaskId, TaskSpec, WaitedOn,
};
use crate::pool;
use crate::stores::BusError;

/// What the sweep of unfinished tasks found of a task.
#[derive(Debug, Clone)]
pub enum Abandoned {
    /// Its live data is gone.
    Gone,
    /// It is set to end (by this call, failed, or before it): write it to Postgres and store it.
    Ending(Box<TaskSnapshot>),
}

impl Tasks {
    /// Run an entry of the tasks' timetable that is due.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached, refuses a write, or what it holds of the task
    /// does not decode.
    pub async fn run_due(&self, due: &TaskDue, now_ms: u64) -> Result<(), BusError> {
        match due {
            TaskDue::Deadline { task } => {
                if self.backend.deadline(*task, now_ms).await? == Once::Now {
                    tracing::debug!(task_id = %task, "deadline: task handed back");
                }
                Ok(())
            }
            TaskDue::Store { task } => self.backend.store_due(*task, now_ms).await,
            TaskDue::Pace { task } => {
                if self.backend.pace(*task, now_ms).await? == Once::Now {
                    tracing::debug!(task_id = %task, "pace: crawl handed back");
                }
                Ok(())
            }
            TaskDue::ScrapeLease { task, step } => {
                let Some(live) = self.backend.task(*task).await? else {
                    return Ok(());
                };
                if live.has_result {
                    return Ok(());
                }
                match live.plan.as_ref().and_then(|plan| plan.step(*step)) {
                    Some(step) => self.give_up(&live.spec, step, now_ms).await,
                    None => Ok(()),
                }
            }
        }
    }

    /// The sweep: ends a task whose events were lost (a crash) as failed with what it was waiting
    /// on, cancelling outstanding work, regardless of what a planner read.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached, refuses a write, or what it holds of the task
    /// does not decode.
    pub async fn abandon(&self, id: TaskId, now_ms: u64) -> Result<Abandoned, BusError> {
        let Some(snapshot) = self.backend.snapshot(id).await? else {
            return Ok(Abandoned::Gone);
        };
        if snapshot.result.is_some() {
            return Ok(Abandoned::Ending(Box::new(snapshot)));
        }
        let task_item = self
            .backend
            .states(pool::TASKS, &[id.to_string()])
            .await?
            .pop();
        let (waited, what) = self.pending(&snapshot, task_item).await;
        let failure = Failure::new(
            FailureReason::Timeout,
            format!("not finished {UNFINISHED_AFTER_MS} ms after its deadline: {what}"),
        )
        .waiting_on(waited);
        let result = decide::failed(&snapshot.spec, failure, TaskEnd::Deadline, now_ms);
        let end = End {
            result: &result,
            plan: None,
            read: None,
            now_ms,
        };
        match self.backend.end(&end).await? {
            Ending::Ended { now, snapshot } => {
                if now {
                    ended_log(&result);
                }
                Ok(Abandoned::Ending(snapshot))
            }
            // A write made whatever was read is never refused.
            Ending::Gone | Ending::Refused => Ok(Abandoned::Gone),
        }
    }

    /// Give up a step that has not settled, at its scrape lease's end.
    async fn give_up(&self, spec: &TaskSpec, step: &Step, now_ms: u64) -> Result<(), BusError> {
        let kind = &step.scraper;
        let (pool, item) = (pool::steps(kind), item_id(spec.id, step.id));
        let g = GiveUp {
            step: step.id,
            item: StepItem {
                pool: &pool,
                id: &item,
            },
            kept: lost(step.id, kind),
            now_ms,
        };
        if let Some(at) = self.backend.give_up(spec.id, &g).await? {
            let message = &g.kept.at(at).message;
            tracing::info!(task_id = %spec.id, step_id = step.id, %message, "step given up");
        }
        Ok(())
    }
}

/// The failure step `step` of kind `kind` given up at its lease's end is kept with, by where its
/// item stood.
fn lost(step: StepId, kind: &ScraperKind) -> ByPlace<Failure> {
    let lost = |what: &str| {
        Failure::new(
            FailureReason::Lost,
            format!("step {step} on {kind}: {what}"),
        )
        .waiting_on(WaitedOn::Step {
            scraper: kind.clone(),
        })
    };
    ByPlace {
        open: Failure::new(
            FailureReason::NotTaken,
            format!("step {step} was not taken by a scraper of kind {kind} before its deadline"),
        )
        .waiting_on(WaitedOn::Scraper {
            scraper: kind.clone(),
        }),
        claimed: lost(
            "its scraper did not report by the end of its lease; it stopped or lost its connection",
        ),
        absent: lost("it left its pool without its report reaching the task"),
    }
}
