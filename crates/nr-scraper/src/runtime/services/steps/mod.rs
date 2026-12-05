//! One picked step, from pool item to its single `step_finished`.

pub(crate) mod draft;
mod report;
mod work;

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/steps/mod.rs"]
mod tests;

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use crate::interfaces::{EngineNotes, Traffic};
use async_trait::async_trait;
use futures::FutureExt;
use nr_shared::cancel::CancelRegistry;
use nr_shared::model::{Failure, FailureReason, ScrapeJob, StepId, StepRecord, TaskId};
use nr_shared::pool::Handled;
use nr_shared::tasks::{PickedStep, StepStart};
use nr_shared::time::Clock;
use tokio::time::Instant;

use self::draft::Draft;
pub(crate) use self::draft::Runner;
pub(crate) use self::report::Reporter;
pub(crate) use self::work::Fetch;

/// The work of one step; the runner around it owns cancel, deadline, panics and reporting.
#[async_trait]
pub(crate) trait StepWork: Send + Sync + 'static {
    /// Do the step.
    async fn run(
        &self,
        job: &ScrapeJob,
        start: &StepStart,
        draft: &mut Draft,
        deadline: Instant,
    ) -> Result<(), Failure>;
}

/// Where a finished step's record goes, and that a step is late.
#[async_trait]
pub(crate) trait Report: Send + Sync + 'static {
    /// The step finished.
    async fn step_finished(
        &self,
        record: &StepRecord,
        start: &StepStart,
        deadline_at_ms: u64,
    ) -> Handled;

    /// Step `step` of task `task` is late: its document has not come in its time
    /// (`Step::late_after_ms`).
    async fn late(&self, task: TaskId, step: StepId);
}

#[derive(Clone)]
pub(crate) struct StepRunner {
    runner: Runner,
    work: Arc<dyn StepWork>,
    report: Arc<dyn Report>,
    cancels: CancelRegistry,
    /// What a step's deadline is read by.
    clock: Clock,
}

enum Stop {
    Canceled,
    /// The step's traffic is spent.
    Spent(u64),
    Deadline,
    Done(Result<Result<(), Failure>, Box<dyn std::any::Any + Send>>),
}

fn canceled() -> Failure {
    Failure::new(FailureReason::Canceled, "step canceled")
}

/// Its task's traffic was spent when the step was taken.
fn nothing_left() -> Failure {
    Failure::new(
        FailureReason::UsageLimit,
        "not begun: its task's traffic was spent when the step was taken, nothing of it was left",
    )
}

/// The step sent and received through its exit what `traffic` counted, reaching the `left` bytes it
/// was given when it was taken.
fn spent(traffic: &Traffic, left: u64) -> Failure {
    Failure::new(
        FailureReason::UsageLimit,
        format!(
            "stopped: its traffic is spent, {} bytes sent and received through the exit of the {left} it was given when it was taken",
            traffic.bytes()
        ),
    )
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(std::string::ToString::to_string)
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_string())
}

impl StepRunner {
    pub(crate) fn new(
        runner: Runner,
        work: Arc<dyn StepWork>,
        report: Arc<dyn Report>,
        cancels: CancelRegistry,
        clock: Clock,
    ) -> Self {
        Self {
            runner,
            work,
            report,
            cancels,
            clock,
        }
    }

    /// Run one step, claimed at `claimed_at_ms`, and report it exactly once, whatever happens.
    pub(crate) async fn handle(&self, picked: PickedStep, claimed_at_ms: u64) -> Handled {
        let PickedStep { job, start } = picked;
        let record = self.execute(&job, &start, claimed_at_ms).await;
        match &record.failure {
            None => tracing::info!(
                task_id = %job.task_id, step_id = job.step_id, delivers = ?job.delivers, status = ?record.http_status,
                bytes = record.bytes, total_ms = record.timings.total_ms, "step succeeded"
            ),
            Some(f) => tracing::info!(
                task_id = %job.task_id, step_id = job.step_id, delivers = ?job.delivers, status = ?record.http_status,
                reason = f.reason.as_str(), blame = f.blame().as_str(), message = %f.message, "step failed"
            ),
        }
        self.report
            .step_finished(&record, &start, job.deadline_at_ms)
            .await
    }

    async fn execute(&self, job: &ScrapeJob, start: &StepStart, claimed_at_ms: u64) -> StepRecord {
        let started = Instant::now();
        let guard = self.cancels.register(job.task_id, job.step_id);
        // What the step may send and receive through its exit: what its task had left when it was
        // taken.
        let traffic = Traffic::new(job.traffic_left_bytes);
        let mut draft = Draft {
            claimed_at_ms,
            traffic: traffic.clone(),
            ..Draft::default()
        };
        // When the step is late, by its plan (none: never).
        let late_after_ms = start
            .plan
            .as_ref()
            .and_then(|plan| plan.step(job.step_id))
            .and_then(|step| step.late_after_ms);
        let late = self.late(job, claimed_at_ms, late_after_ms, draft.notes.clone());

        let failure = 'step: {
            // Nothing left: not begun, so nothing is sent.
            if traffic.is_spent() {
                break 'step Some(nothing_left());
            }
            let remaining = self.clock.remaining(job.deadline_at_ms);
            if remaining.is_zero() {
                break 'step Some(Failure::new(
                    FailureReason::Timeout,
                    "deadline passed before the step started",
                ));
            }
            let deadline = Instant::now() + remaining;
            let token = guard.token().clone();
            #[expect(
                clippy::disallowed_methods,
                reason = "the step's deadline: an upper bound"
            )]
            let stop = {
                let work = AssertUnwindSafe(self.work.run(job, start, &mut draft, deadline))
                    .catch_unwind();
                // The step is watched for lateness while it works; telling it late does not stop
                // it.
                let work = async {
                    tokio::pin!(work);
                    tokio::select! {
                        biased;
                        res = &mut work => return res,
                        () = late => {}
                    }
                    work.await
                };
                // Each stop drops the work where it stands.
                tokio::select! {
                    biased;
                    () = token.cancelled() => Stop::Canceled,
                    // Its own stop, as a cancel's: the work is dropped.
                    left = traffic.spent() => Stop::Spent(left),
                    () = tokio::time::sleep_until(deadline) => Stop::Deadline,
                    res = work => Stop::Done(res),
                }
            };
            match stop {
                Stop::Canceled => Some(canceled()),
                Stop::Spent(left) => Some(spent(&traffic, left)),
                Stop::Deadline => Some(draft.deadline_failure(job, &self.runner)),
                Stop::Done(Ok(Ok(()))) => None,
                Stop::Done(Ok(Err(failure))) => Some(failure),
                Stop::Done(Err(panic)) => {
                    let message = panic_message(panic.as_ref());
                    tracing::error!(task_id = %job.task_id, step_id = job.step_id, %message, "scrape step panicked");
                    Some(Failure::internal(format!("scraper panicked: {message}")))
                }
            }
        };
        drop(guard);
        if let Some(release) = draft.release.take() {
            release.finish(failure.is_none());
        }
        draft.into_record(job, &self.runner, claimed_at_ms, failure, started.elapsed())
    }

    /// Tell the step late when its document has not come `after_ms` after its scraper took it
    /// (`claimed_at_ms`).
    async fn late(
        &self,
        job: &ScrapeJob,
        claimed_at_ms: u64,
        after_ms: Option<u64>,
        notes: EngineNotes,
    ) {
        let Some(after_ms) = after_ms else {
            return;
        };
        tokio::select! {
            biased;
            () = notes.document() => {}
            () = self.clock.sleep_until_ms(claimed_at_ms + after_ms) => {
                tracing::info!(task_id = %job.task_id, step_id = job.step_id, after_ms, "step late: no document yet");
                self.report.late(job.task_id, job.step_id).await;
            }
        }
    }
}
