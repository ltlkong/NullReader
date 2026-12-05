use std::error::Error;
use std::time::Duration;

use async_trait::async_trait;
use nr_shared::model::{StepId, StepRecord, TaskId};
use nr_shared::pool::Handled;
use nr_shared::retry::{self, Backoff, Bound};
use nr_shared::tasks::{StepStart, Tasks, lease_end};

use tracing::Instrument;

use super::Report;

/// Waits after failed attempts: 100 ms doubling up to 2 s, jittered.
const AGAIN_AFTER: Backoff = Backoff::new(Duration::from_millis(100), Duration::from_secs(2));

/// Finishes steps through task management's state machine.
pub(crate) struct Reporter {
    tasks: Tasks,
}

impl Reporter {
    pub(crate) fn new(tasks: Tasks) -> Self {
        Self { tasks }
    }
}

#[async_trait]
impl Report for Reporter {
    async fn step_finished(
        &self,
        record: &StepRecord,
        start: &StepStart,
        deadline_at_ms: u64,
    ) -> Handled {
        let clock = self.tasks.clock();
        let bound = Bound::Before {
            clock,
            at_ms: lease_end(deadline_at_ms),
        };
        let span =
            tracing::error_span!("report", task_id = %record.task_id, step_id = record.step_id);
        let finished = retry::until(AGAIN_AFTER, bound, "finishing the step", || async {
            let now = clock.now_ms();
            self.tasks
                .step_finished(start, record, now)
                .await
                .map_err(Box::<dyn Error + Send + Sync>::from)
        })
        .instrument(span)
        .await;
        finished.unwrap_or_else(|err| {
            tracing::error!(task_id = %record.task_id, step_id = record.step_id, error = %nr_shared::error::chain(&*err), "finishing the step failed until its lease end; the step is given up");
            Handled::Done
        })
    }

    /// Said once: a write that failed is reported with why, and the step is not told late again.
    async fn late(&self, task: TaskId, step: StepId) {
        let now = self.tasks.clock().now_ms();
        if let Err(err) = self.tasks.late(task, step, now).await {
            tracing::error!(task_id = %task, step_id = step, error = %nr_shared::error::chain(&err), "telling the step late failed");
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/steps/report.rs"]
mod tests;
