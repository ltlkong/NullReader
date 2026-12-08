//! What the planner does with a task: makes it live, picks it, writes its plan or a parent's turn,
//! lets it go, ends it and, once Postgres holds it, finishes it.

use std::future::Future;
use std::sync::Arc;

use futures::FutureExt;
use tokio_util::sync::CancellationToken;

use super::due::{self, SyncDue};
use super::items::{step_offers, upload_offers};
use super::{
    Counters, End, Ending, Once, PickedTask, PlanWrite, Stored, TaskSnapshot, Tasks, Turn, decide,
    ended_log,
};
use crate::machine::Capacity;
use crate::model::{
    ChildEnd, Failure, FailureReason, Plan, ScraperKind, TaskEnd, TaskEnded, TaskId, TaskResult,
    TaskSpec, UploadSpec,
};
use crate::pool::{self, Claim, Handled, Picked, PickerConfig};
use crate::producer::Conversion;
use crate::stores::{BusError, Changes};

impl Tasks {
    /// Make a task live, `todo`, after its row is in Postgres: its live
    /// data, its item in the task pool and its deadline in the timetable,
    /// in one write ([`TaskStore::create`](super::TaskStore::create)).
    ///
    /// # Errors
    ///
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn create(&self, spec: &TaskSpec, now_ms: u64) -> Result<(), BusError> {
        self.backend.create(spec, &[], now_ms).await
    }

    /// Make parse task `spec` live, after its row is in Postgres, its uploaded file `upload` stored:
    /// its live data, `running`, its deadline in the timetable and the parses of the file, one for
    /// each of `conversions` (each parser's share of the file's kind), set in their pools with their
    /// leases, as a win sets its parses, in one write. It has no item in the task pool: the parses'
    /// records hand it back ([`TaskStore::create`](super::TaskStore::create)).
    ///
    /// # Errors
    ///
    /// [`BusError`] when the store cannot be reached or refuses the write;
    /// [`BusError::Refused`], with nothing written, when `conversions` is empty: a parse task is
    /// made with its parses.
    pub async fn create_parsing(
        &self,
        spec: &TaskSpec,
        upload: &UploadSpec,
        conversions: &[Conversion],
        now_ms: u64,
    ) -> Result<(), BusError> {
        let parses = upload_offers(spec, upload, conversions);
        if parses.is_empty() {
            return Err(BusError::Refused(
                "a parse task is made with its parses: none given".into(),
            ));
        }
        self.backend.create(spec, &parses, now_ms).await
    }

    /// The answers to the sync requests of the planner `instance`, until `shutdown`.
    pub fn answers(&self, instance: &str, shutdown: CancellationToken) -> Changes<TaskResult> {
        self.backend.answers(instance, shutdown)
    }

    /// Pick tasks from the task pool until `shutdown`, `capacity` at a time, each read whole with
    /// its claim ([`pool::pick`]).
    pub async fn pick_tasks<F, Fut>(
        &self,
        capacity: Capacity,
        shutdown: CancellationToken,
        handler: F,
    ) where
        F: Fn(Picked<PickedTask>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Handled> + Send + 'static,
    {
        let backend = self.backend.clone();
        let claim: Claim<PickedTask> = Arc::new(move |_prefer, max, now_ms| {
            let backend = backend.clone();
            async move { backend.claim_tasks(max, now_ms).await }.boxed()
        });
        let cfg = PickerConfig {
            pool: pool::TASKS.to_string(),
            capacity,
            clock: self.clock,
        };
        pool::pick(self.backend.pool(), cfg, claim, Vec::new, shutdown, handler).await;
    }

    /// Writes the planner's plan in one write.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn planned(
        &self,
        spec: &TaskSpec,
        plan: &Plan,
        from: usize,
        read: Counters,
        now_ms: u64,
    ) -> Result<Once, BusError> {
        let mut plan = plan.clone();
        for step in plan.steps.iter_mut().skip(from) {
            step.offered_at_ms = now_ms;
        }
        let write = PlanWrite {
            plan: &plan,
            read,
            at_ms: now_ms,
            offers: step_offers(spec, &plan, from),
            proxies: plan
                .steps
                .iter()
                .skip(from)
                .filter_map(|s| s.proxy.as_ref())
                .collect(),
        };
        let done = self.backend.planned(spec.id, &write).await?;
        if done == Once::Now {
            let added = write.offers.len();
            tracing::debug!(task_id = %spec.id, added, "plan written");
        }
        Ok(done)
    }

    /// Writes a parent's turn in one write, refused when the parent is set to
    /// end or its plan was written since `turn.read`. On [`Once::Now`] it
    /// stores the plan and state, takes out the child ends the turn read
    /// ([`Turn::heard`]), makes each of `turn.children` live (rows must
    /// already be in Postgres) and sets the pace entry at
    /// [`Turn::pace_due_at_ms`]; the ends that came since stay, and offer the
    /// parent again. Otherwise [`Once::Before`] or [`Once::Gone`]; unmade
    /// children stay `todo` and the sweep fails them. See [`TaskStore::turn`](super::TaskStore::turn).
    ///
    /// # Errors
    ///
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn turn(&self, parent: TaskId, turn: &Turn<'_>) -> Result<Once, BusError> {
        let done = self.backend.turn(parent, turn).await?;
        if done == Once::Now {
            let made = turn.children.len();
            tracing::debug!(task_id = %parent, made, "turn written");
        }
        Ok(done)
    }

    /// Lets task `id` go with nothing to write, as the planner read it (`read`): its item leaves
    /// the task pool, or is set open again when the task was handed back since (one write,
    /// [`TaskStore::release`](super::TaskStore::release)). What a planner does when the task waits for what runs.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn release(&self, id: TaskId, read: Counters, now_ms: u64) -> Result<Once, BusError> {
        let done = self.backend.release(id, read, now_ms).await?;
        if done == Once::Before {
            tracing::debug!(task_id = %id, "released: handed back or planned since it was read");
        }
        Ok(done)
    }

    /// Sets the task to end with `result`, checked against `read`, in one write.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached, refuses the write, or what it holds of the
    /// task does not decode.
    pub async fn end(
        &self,
        read: &TaskSnapshot,
        plan: Option<&Plan>,
        result: &TaskResult,
        now_ms: u64,
    ) -> Result<Ending, BusError> {
        let end = End {
            result,
            plan,
            read: Some(read.counters()),
            now_ms,
        };
        let ending = self.backend.end(&end).await?;
        if let Ending::Ended { now: true, .. } = &ending {
            ended_log(result);
        }
        Ok(ending)
    }

    /// The result a task whose deadline passed ends with at `now_ms`, one rule whoever reads the
    /// deadline passed.
    pub async fn deadline_failure(&self, snapshot: &TaskSnapshot, now_ms: u64) -> TaskResult {
        let failure = if let Some(failure) = decide::deadline_after_last_route(snapshot) {
            failure
        } else {
            let (waited, what) = self.pending(snapshot, None).await;
            Failure::new(
                FailureReason::Timeout,
                format!("the task's deadline passed {what}"),
            )
            .waiting_on(waited)
        };
        decide::failed(&snapshot.spec, failure, TaskEnd::Deadline, now_ms)
    }

    /// Finishes a task already written to Postgres as `held`, in one write.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn stored(
        &self,
        spec: &TaskSpec,
        snapshot: Option<&TaskSnapshot>,
        held: &TaskResult,
    ) -> Result<(), BusError> {
        let plan = snapshot.and_then(|s| s.plan.as_ref());
        let attempts = snapshot.map_or(&[][..], |s| s.attempts.as_slice());
        let winner = snapshot.and_then(|s| s.winner);
        let ended = TaskEnded::of(spec, plan, attempts, winner, held);
        let dues = due::entries(spec, plan);
        let sync = SyncDue::of(spec);
        let child_end = spec.parent.and_then(|_| child_end(spec, snapshot, held));
        let at_ms = self.clock.now_ms();
        let stored = Stored {
            task: spec.id,
            ended: ended.as_ref(),
            dues: &dues,
            sync: &sync,
            answer: spec.reply_to.as_deref().map(|planner| (planner, held)),
            live: snapshot.is_some(),
            child_end: spec.parent.zip(child_end.as_ref()),
            at_ms,
        };
        self.backend.stored(&stored).await
    }

    /// How many users' steps wait for a scraper of `kind` (open in its pool, not set behind them).
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached.
    pub async fn steps_waiting(&self, kind: &ScraperKind) -> Result<u64, BusError> {
        self.backend.pool().waiting(&pool::steps(kind)).await
    }
}

/// What a parent reads of its child `spec` that ended as `held` (as Postgres holds it),
/// `snapshot` its live data when it was set to end; none for a task with no address, which is no
/// child (a child is a scrape, made at its address).
fn child_end(
    spec: &TaskSpec,
    snapshot: Option<&TaskSnapshot>,
    held: &TaskResult,
) -> Option<ChildEnd> {
    Some(ChildEnd {
        task_id: spec.id,
        url: spec.url.clone()?,
        replied_url: snapshot
            .and_then(TaskSnapshot::replied_url)
            .map(str::to_owned),
        status: held.status(),
        artifacts: held.artifacts().to_vec(),
        error: held.failure().map(|(cause, _)| cause.clone()),
        traffic_bytes: snapshot.map_or(0, |s| s.traffic_bytes),
        scraper: held.scraper().cloned(),
        total_ms: held.total_ms(),
        not_made: match held {
            TaskResult::Success { not_made, .. } => not_made.clone(),
            TaskResult::Failed { .. } => Vec::new(),
        },
        ended: held.failure().map(|(_, ended)| ended.clone()),
    })
}
