//! One picked step, from pool item to its single `step_finished`.

pub(crate) mod draft;
mod report;
mod work;

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/steps/mod.rs"]
mod tests;

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use crate::interfaces::{EngineNotes, Noted, Signal, Traffic};
use async_trait::async_trait;
use futures::FutureExt;
use nr_shared::cancel::CancelRegistry;
use nr_shared::model::{Failure, FailureReason, ScrapeJob, StepId, StepRecord, TaskId};
use nr_shared::pool::Handled;
use nr_shared::tasks::{PickedStep, StepStart};
use nr_shared::time::Clock;
use tokio::time::Instant;

pub(crate) use self::draft::Runner;
use self::draft::{Draft, stood};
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

    /// Step `step` of task `task` is late ([`StepRunner::late`]): its document not whole and parsed
    /// in its time (`Step::late_after_ms`), or its way through its exit not open in its time
    /// (`Step::exit_late_after_ms`).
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
    /// Cancelled, the step standing as noted then.
    Canceled(Box<Noted>),
    /// The step's traffic is spent.
    Spent(u64),
    /// Its deadline came, the step standing as noted then.
    Deadline(Box<Noted>),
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
        let step = start.plan.as_ref().and_then(|plan| plan.step(job.step_id));
        let bounds = Bounds {
            document_ms: step.and_then(|step| step.late_after_ms),
            exit_ms: step.and_then(|step| step.exit_late_after_ms),
        };
        let late = self.late(job, claimed_at_ms, bounds, draft.notes.clone());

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
            // Where the step stands is read as it is stopped, before its work is dropped (a way
            // through its exit being opened is no longer one once dropped).
            let notes = draft.notes.clone();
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
                    noted = async {
                        token.cancelled().await;
                        notes.noted()
                    } => Stop::Canceled(Box::new(noted)),
                    // Its own stop, as a cancel's: the work is dropped.
                    left = traffic.spent() => Stop::Spent(left),
                    noted = async {
                        tokio::time::sleep_until(deadline).await;
                        notes.noted()
                    } => Stop::Deadline(Box::new(noted)),
                    res = work => Stop::Done(res),
                }
            };
            match stop {
                Stop::Canceled(noted) => Some(canceled().waiting_on(stood(&noted, &self.runner))),
                Stop::Spent(left) => Some(spent(&traffic, left)),
                Stop::Deadline(noted) => Some(draft.deadline_failure(job, &self.runner, &noted)),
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
        draft.into_record(job, &self.runner, claimed_at_ms, failure, started)
    }

    /// Tell the step late by the first of its stages ([`Bounds::stages`]) whose bound passes with
    /// the step still standing in it, noting where it stood then (`StepRecord::late`). The one
    /// watcher of lateness (owner, 2026-12-08): its engine only tells the signals its step reached
    /// ([`EngineNotes`]), and it decides from them, the clock and the bounds its plan gave. Woken
    /// by those signals and the clock alone; past its document parsed, never late.
    async fn late(&self, job: &ScrapeJob, claimed_at_ms: u64, bounds: Bounds, notes: EngineNotes) {
        let stages = bounds
            .stages()
            .map(|stage| Box::pin(self.stage(stage, claimed_at_ms, &notes)));
        let why = tokio::select! {
            biased;
            () = notes.reached(Signal::DocumentParsed) => return,
            (why, _, _) = futures::future::select_all(stages) => why,
        };
        // Where it stands now, its work going on: its exit, the site or its own scraper.
        let at = stood(&notes.noted(), &self.runner);
        tracing::info!(task_id = %job.task_id, step_id = job.step_id, ?bounds, stood = ?at, "step late: {why}");
        notes.went_late(at);
        self.report.late(job.task_id, job.step_id).await;
    }

    /// Why the step is late in `stage`, once its bound from its start passed with the step still
    /// standing in it; never otherwise.
    async fn stage(&self, stage: Stage, claimed_at_ms: u64, notes: &EngineNotes) -> &'static str {
        let Some(bound_ms) = stage.bound_ms else {
            return std::future::pending().await;
        };
        let from_ms = match stage.from {
            None => claimed_at_ms,
            Some(signal) => {
                notes.reached(signal).await;
                self.clock.now_ms()
            }
        };
        self.clock.sleep_until_ms(from_ms + bound_ms).await;
        if !(stage.standing)(&notes.noted()) {
            return std::future::pending().await;
        }
        stage.why
    }
}

/// When a step is late, by its plan ([`StepRunner::late`]); none: never by that bound.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    /// Its document not whole and parsed this long after its scraper took it
    /// (`Step::late_after_ms`).
    document_ms: Option<u64>,
    /// Its way through its exit not open this long after it was first asked
    /// (`Step::exit_late_after_ms`).
    exit_ms: Option<u64>,
}

/// A stage of a step, watched for lateness ([`StepRunner::late`]): it starts at a signal its engine
/// tells, or when its scraper took the step, and the step is late in it once its bound from then
/// passed with the step still standing in it.
struct Stage {
    /// The signal it starts at; none: when its scraper took the step.
    from: Option<Signal>,
    /// The step still stands in it, by what was noted.
    standing: fn(&Noted) -> bool,
    /// Its bound from its start; none: never late in it.
    bound_ms: Option<u64>,
    /// Why a step is late in it.
    why: &'static str,
}

impl Bounds {
    /// The stages a step is late in, each with its bound (owner, 2026-12-08), in the order a step
    /// goes through them.
    fn stages(self) -> [Stage; 2] {
        [
            // Its exit: from its way through it first asked, while that way is still being opened
            // and none opened. A way open in time leaves the document's bound alone.
            Stage {
                from: Some(Signal::WayAsked),
                standing: |noted| noted.at_exit() && !noted.way_opened,
                bound_ms: self.exit_ms,
                why: "its way through its exit not open in its time",
            },
            // Its document: from its scraper taking it, until its document came whole and was
            // parsed.
            Stage {
                from: None,
                standing: |noted| noted.document_parsed.is_none(),
                bound_ms: self.document_ms,
                why: "its document not whole and parsed in its time",
            },
        ]
    }
}
