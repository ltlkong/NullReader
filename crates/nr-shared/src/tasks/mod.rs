//! Task management: one [`Tasks`] API every service calls, over one storage
//! interface ([`TaskStore`]; [`crate::valkey::ValkeyTaskStore`] in use).
//!
//! * Planner: [`Tasks::create`], [`Tasks::answers`], [`Tasks::pick_tasks`],
//!   decides by [`decide`], writes [`Tasks::planned`] or [`Tasks::turn`],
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
//! Failures add their traffic and requeue. Leases and the deadline are run
//! from the timetable (`due`); a store that falls due requeues an unstored
//! ended task; the sweep ends tasks a crash left.
//!
//! **Parents** (crawl, map, search: [`TaskTypeSpec::Crawl`],
//! [`TaskTypeSpec::Map`], [`TaskTypeSpec::Search`]) make child scrape tasks
//! via [`Tasks::turn`]; child ends are recorded in the parent ([`ChildEnd`],
//! [`fields::CHILD_END`]); pacing uses [`Turn::pace`]; open children outlive
//! an ended parent.
//!
//! **Followers** ([`follow_key`]): a scrape made while an identical one is
//! open follows it ([`TaskSnapshot::leader`]) and ends with its result
//! ([`decide::follows`]), announcing nothing.
//!
//! Live data expires an hour after the deadline. Writes to a gone task do
//! nothing, and each task ends exactly once. Side effects beyond the task
//! (proxy marks, learning, success exits, sessions) are left after the
//! task's write by the first report only ([`TaskStore::leave`]); losing them
//! never changes an outcome.
//!
//! [`TaskTypeSpec::Crawl`]: crate::model::TaskTypeSpec::Crawl
//! [`TaskTypeSpec::Map`]: crate::model::TaskTypeSpec::Map
//! [`TaskTypeSpec::Search`]: crate::model::TaskTypeSpec::Search

mod context;
pub mod decide;
mod due;
pub mod ends;
mod follow;
mod items;
#[cfg(test)]
#[path = "../../tests/support/tasks/memory.rs"]
mod memory;
mod store;

#[cfg(test)]
#[path = "../../tests/support/tasks/scenarios.rs"]
mod scenarios;
#[cfg(test)]
#[path = "../../tests/unit/tasks/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/live/tasks/mod.rs"]
mod live;

use std::future::Future;
use std::sync::Arc;

use futures::FutureExt;
use tokio_util::sync::CancellationToken;

pub use context::{ContextError, StepStart, TaskContext};
pub use due::entries as due_entries;
pub use due::{
    REPORT_MARGIN_MS, STORE_WITHIN_MS, SYNC_TIMETABLE, SyncDue, TIMETABLE, TaskDue, lease_end,
};
pub use follow::follow_key;
pub use items::{ParseOffer, StepOffer, item_id, picked_parse, picked_step};
use items::{parse_offers, step_offers};
#[cfg(test)]
pub use memory::{MemoryState, MemoryTask, MemoryTaskStore};
pub(crate) use store::json;
pub use store::{
    ByPlace, Counters, End, Ending, ExitUse, Follower, GiveUp, GiveUpParse, LiveTask, Once, Parse,
    ParseEnd, PickedParse, PickedStep, PickedTask, PlanWrite, StepItem, Stored, TaskSnapshot,
    TaskStore, Traces, Turn, Win, WinDone, counter, fields, given_up_steps, snapshot_of,
};

use crate::bus::{BusError, Changes, Heard};
use crate::cancel::CancelRegistry;
use crate::error::chain;
use crate::learning;
use crate::machine::Capacity;
use crate::model::{
    ChildEnd, Failure, FailureReason, LiveState, ParseRecord, ParseSpec, Plan, ProxyRef,
    RouteState, ScrapeJob, ScraperKind, Step, StepId, StepRecord, TaskEnd, TaskEnded, TaskId,
    TaskResult, TaskSpec, WaitedOn,
};
use crate::pool::{self, Claim, Handled, ItemState, Picked, PickerConfig};
use crate::producer::Conversion;
use crate::proxy_pool::StepMark;
use crate::time::Clock;

/// The bytes a page may send and receive through exits.
pub const TRAFFIC_LIMIT_BYTES: u64 = 64 * 1024 * 1024;

/// The bytes task `spec`, having used `used`, may still send and receive through the exits.
pub fn traffic_left(spec: &TaskSpec, used: u64) -> u64 {
    spec.traffic_limit_bytes.saturating_sub(used)
}

/// What a crawl or a map reads of its child `spec` that ended as `held` (as Postgres holds it),
/// `snapshot` its live data when it was set to end.
fn child_end(spec: &TaskSpec, snapshot: Option<&TaskSnapshot>, held: &TaskResult) -> ChildEnd {
    ChildEnd {
        task_id: spec.id,
        url: spec.url.clone(),
        // A follower's, its leader's.
        replied_url: snapshot
            .and_then(TaskSnapshot::replied_url)
            .map(str::to_owned),
        status: held.status(),
        artifacts: held.artifacts().to_vec(),
        error: held.failure().map(|(cause, _)| cause.clone()),
        traffic_bytes: snapshot.map_or(0, |s| s.traffic_bytes),
    }
}

/// What the sweep of unfinished tasks found of a task.
#[derive(Debug, Clone)]
pub enum Abandoned {
    /// Its live data is gone.
    Gone,
    /// It is set to end (by this call, failed, or before it): write it to Postgres and store it.
    Ending(Box<TaskSnapshot>),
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

    // ---- making a task, and reading it

    /// Make a task live, `todo`, after its row is in Postgres: its live
    /// data, its item in the task pool and its deadline in the timetable,
    /// in one write, a scrape holding the key of its request
    /// ([`follow_key`]); or, a scrape whose key an open task holds, that
    /// task's follower, with neither item nor deadline of its own (see
    /// [`TaskStore::create`]).
    ///
    /// # Errors
    ///
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn create(&self, spec: &TaskSpec, now_ms: u64) -> Result<(), BusError> {
        self.backend.create(spec, now_ms).await
    }

    /// Where the task stands in its live data, or `None` once it is gone.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached.
    pub async fn status(&self, id: TaskId) -> Result<Option<LiveState>, BusError> {
        Ok(self.backend.statuses(&[id]).await?.pop().flatten())
    }

    /// Where each of `ids` stands in its live data, in their order, in one read.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached.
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

    /// Where the task's steps that have neither reported nor been given up stand in their pools.
    pub async fn in_pool(
        &self,
        id: TaskId,
        snapshot: &TaskSnapshot,
    ) -> Vec<(StepId, Result<ItemState, String>)> {
        let steps: Vec<(StepId, String, String)> = unreported(snapshot)
            .into_iter()
            .map(|(step, pool)| (step, pool, item_id(id, step)))
            .collect();
        let states = self.states_of(id, &steps).await;
        let mut out: Vec<(StepId, Result<ItemState, String>)> =
            steps.iter().map(|(step, _, _)| *step).zip(states).collect();
        out.sort_by_key(|(step, _)| *step);
        out
    }

    /// The answers to the sync requests of the planner `instance`, until `shutdown`.
    pub fn answers(&self, instance: &str, shutdown: CancellationToken) -> Changes<TaskResult> {
        self.backend.answers(instance, shutdown)
    }

    // ---- the planner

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

    /// Writes a crawl's or map's turn in one write, checked like
    /// [`Tasks::planned`] against `turn.read`. On [`Once::Now`] it stores the
    /// plan and state, marks the read child ends as heard, makes each of
    /// `turn.children` live (rows must already be in Postgres) and sets the
    /// pace entry at [`Turn::pace_due_at_ms`]. Otherwise [`Once::Before`] (the
    /// parent was requeued) or [`Once::Gone`]; unmade children stay `todo` and
    /// the sweep fails them. See [`TaskStore::turn`].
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
        let follow = follow_key(&read.spec);
        let end = End {
            result,
            plan,
            read: Some(read.counters()),
            follow: follow.as_deref(),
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
        let parses = snapshot.map_or(&[][..], |s| s.parses.as_slice());
        let follows = snapshot.is_some_and(|s| s.leader.is_some());
        let winner = snapshot.and_then(|s| s.winner);
        let ended = (!follows).then(|| TaskEnded::of(spec, plan, attempts, winner, held));
        let dues = due::entries(spec, plan, parses);
        let sync = SyncDue::of(spec);
        let child_end = spec.parent.map(|_| child_end(spec, snapshot, held));
        let at_ms = self.clock.now_ms();
        let followers: Vec<TaskResult> = snapshot
            .map_or(&[][..], |s| s.followers.as_slice())
            .iter()
            .map(|follower| decide::follows(held, follower, at_ms))
            .collect();
        let stored = Stored {
            task: spec.id,
            ended: ended.as_ref(),
            dues: &dues,
            sync: &sync,
            answer: spec.reply_to.as_deref().map(|planner| (planner, held)),
            live: snapshot.is_some(),
            child_end: spec.parent.zip(child_end.as_ref()),
            followers: &followers,
            replied: snapshot.and_then(TaskSnapshot::replied_url),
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

    // ---- the scrapers

    /// Pick the steps of scraper kind `kind` until `shutdown`, `capacity` at a time, each read with
    /// its task.
    pub async fn pick_steps<P, F, Fut>(
        &self,
        kind: &ScraperKind,
        capacity: Capacity,
        prefer: P,
        shutdown: CancellationToken,
        handler: F,
    ) where
        P: Fn() -> Vec<String> + Send + 'static,
        F: Fn(Picked<PickedStep>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Handled> + Send + 'static,
    {
        let pool = pool::steps(kind);
        let backend = self.backend.clone();
        let name = pool.clone();
        let claim: Claim<PickedStep> = Arc::new(move |prefer, max, now_ms| {
            let (backend, name) = (backend.clone(), name.clone());
            async move { backend.claim_steps(&name, &prefer, max, now_ms).await }.boxed()
        });
        let cfg = PickerConfig {
            pool,
            capacity,
            clock: self.clock,
        };
        pool::pick(self.backend.pool(), cfg, claim, prefer, shutdown, handler).await;
    }

    /// Stop the steps and parses cancelled, in `registry`, until `shutdown`.
    pub fn follow_cancels(&self, registry: CancelRegistry, shutdown: CancellationToken) {
        let mut cancels = self.backend.cancels(shutdown);
        let backend = self.backend.clone();
        tokio::spawn(async move {
            while let Some(heard) = cancels.recv().await {
                match heard {
                    Heard::Change(signal) => registry.cancel(signal),
                    Heard::Lost => {}
                    Heard::Subscribed => {
                        let running = registry.running();
                        match backend.stopped(&running).await {
                            Ok(stopped) => running
                                .into_iter()
                                .zip(stopped)
                                .filter(|(_, stopped)| *stopped)
                                .for_each(|(signal, _)| registry.cancel(signal)),
                            Err(err) => tracing::error!(
                                error = %chain(&err),
                                "the work running could not be checked for cancels missed"
                            ),
                        }
                    }
                }
            }
        });
    }

    /// Marks step `step` of task `id` as late ([`Step::late_after_ms`]).
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn late(&self, id: TaskId, step: StepId, now_ms: u64) -> Result<bool, BusError> {
        let told = self.backend.late(id, step, now_ms).await?;
        if told {
            tracing::debug!(task_id = %id, step_id = step, "step late: task handed back");
        }
        Ok(told)
    }

    /// A step finished, whatever the result: `start` is what its claim read of its task.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached, refuses a write, or what it holds of the task
    /// does not decode.
    pub async fn step_finished(
        &self,
        start: &StepStart,
        o: &StepRecord,
        now_ms: u64,
    ) -> Result<Handled, BusError> {
        if start.background {
            let (pool, item) = (pool::steps(&o.scraper), item_id(o.task_id, o.step_id));
            let item = StepItem {
                pool: &pool,
                id: &item,
            };
            self.backend.background_reported(o, item).await?;
            return Ok(Handled::Removed);
        }
        let Some(spec) = &start.spec else {
            // Already in Postgres and wiped (a late loser), or expired.
            self.gone(o, None, None, now_ms).await;
            return Ok(Handled::Done);
        };
        // A step is set only by a plan's write, so a claim that read no plan or no such step is a
        // code fault.
        let Some(plan) = &start.plan else {
            tracing::error!(task_id = %o.task_id, step_id = o.step_id, "a step's record for a task without a plan");
            return Ok(Handled::Done);
        };
        let Some(step) = plan.step(o.step_id) else {
            tracing::error!(task_id = %o.task_id, step_id = o.step_id, "a step's record for a step its plan does not hold");
            return Ok(Handled::Done);
        };
        if !o.ok() {
            self.failed(spec, plan, step, o, now_ms).await?;
            return Ok(Handled::Removed);
        }
        match decide::delivered(spec, step, o) {
            Ok(conversions) => self.won(spec, plan, step, o, &conversions, now_ms).await?,
            Err(short) => {
                tracing::warn!(task_id = %o.task_id, step_id = o.step_id, message = %short.message, "a success short of the step's share");
                let mut o = o.clone();
                o.failure = Some(short);
                self.failed(spec, plan, step, &o, now_ms).await?;
            }
        }
        Ok(Handled::Removed)
    }

    // ---- the parsers

    /// Pick the parses of parser type `parser` until `shutdown`, `capacity` at a time, each read
    /// with its task and its cancel marker ([`pool::pick`]).
    pub async fn pick_parses<F, Fut>(
        &self,
        parser: &str,
        capacity: Capacity,
        shutdown: CancellationToken,
        handler: F,
    ) where
        F: Fn(Picked<PickedParse>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Handled> + Send + 'static,
    {
        let pool = pool::parses(parser);
        let backend = self.backend.clone();
        let (name, parser) = (pool.clone(), parser.to_string());
        let claim: Claim<PickedParse> = Arc::new(move |_prefer, max, now_ms| {
            let (backend, name, parser) = (backend.clone(), name.clone(), parser.clone());
            async move { backend.claim_parses(&name, &parser, max, now_ms).await }.boxed()
        });
        let cfg = PickerConfig {
            pool,
            capacity,
            clock: self.clock,
        };
        pool::pick(self.backend.pool(), cfg, claim, Vec::new, shutdown, handler).await;
    }

    /// A parse ended, whatever the result.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn parse_finished(
        &self,
        parse: &ParseSpec,
        record: &ParseRecord,
        now_ms: u64,
    ) -> Result<Handled, BusError> {
        let record = decide::parsed(parse, record.clone());
        let (pool, item) = (
            pool::parses(&parse.parser),
            item_id(parse.task_id, parse.step_id),
        );
        let end = ParseEnd {
            spec: parse,
            record: &record,
            item: StepItem {
                pool: &pool,
                id: &item,
            },
            now_ms,
        };
        if self.backend.parsed(&end).await? == Once::Now
            && let Some(failure) = &record.failure
        {
            tracing::info!(task_id = %parse.task_id, parser = %parse.parser, message = %failure.message, "parse failed");
        }
        Ok(Handled::Removed)
    }

    // ---- the worker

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
            TaskDue::ParseLease { task, step, parser } => {
                self.give_up_parse(*task, *step, parser, now_ms).await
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
            format!("not finished three minutes after its deadline: {what}"),
        )
        .waiting_on(waited);
        let result = decide::failed(&snapshot.spec, failure, TaskEnd::Deadline, now_ms);
        let follow = follow_key(&snapshot.spec);
        let end = End {
            result: &result,
            plan: None,
            read: None,
            follow: follow.as_deref(),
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

    // ---- tasks ended

    /// Every task that ended (once Postgres holds it), but a follower, until `shutdown`.
    pub fn ended(&self, shutdown: CancellationToken) -> Changes<TaskEnded> {
        self.backend.ended(shutdown)
    }

    // ---- background steps (not tasks)

    /// Set background step `job` in the pool of scraper kind `kind`, behind every user's step there
    /// ([`pool::behind`]) and without a tag.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn offer_background(
        &self,
        kind: &ScraperKind,
        job: &ScrapeJob,
        now_ms: u64,
    ) -> Result<bool, BusError> {
        let (pool, item) = (pool::steps(kind), item_id(job.task_id, 0));
        let item = StepItem {
            pool: &pool,
            id: &item,
        };
        self.backend
            .offer_background(item, job, pool::behind(now_ms), now_ms)
            .await
    }

    /// The record of background step `job_id`, once it reported.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached, or the record kept does not decode.
    pub async fn background_result(&self, job_id: TaskId) -> Result<Option<StepRecord>, BusError> {
        self.backend.background_result(job_id).await
    }

    /// The ids of the background steps that reported, until `shutdown`.
    pub fn background_results(&self, shutdown: CancellationToken) -> Changes<TaskId> {
        self.backend.background_results(shutdown)
    }

    /// Take background step `job_id` out of the pool of scraper kind `kind` (lost with its
    /// scraper).
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn remove_background(
        &self,
        kind: &ScraperKind,
        job_id: TaskId,
    ) -> Result<(), BusError> {
        let (pool, item) = (pool::steps(kind), item_id(job_id, 0));
        let item = StepItem {
            pool: &pool,
            id: &item,
        };
        self.backend.remove_background(job_id, item).await
    }

    // ---- the state machine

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
            kept: Lost {
                piece: format!("step {}", step.id),
                taker: format!("a scraper of kind {kind}"),
                at: format!("on {kind}"),
                worker: ("scraper", "report"),
                open_on: WaitedOn::Scraper {
                    scraper: kind.clone(),
                },
                lost_on: WaitedOn::Step {
                    scraper: kind.clone(),
                },
            }
            .failures(),
            now_ms,
        };
        if let Some(at) = self.backend.give_up(spec.id, &g).await? {
            let message = &g.kept.at(at).message;
            tracing::info!(task_id = %spec.id, step_id = step.id, %message, "step given up");
        }
        Ok(())
    }

    /// Give up a parse that has no record, at its parse lease's end.
    async fn give_up_parse(
        &self,
        task: TaskId,
        step: StepId,
        parser: &str,
        now_ms: u64,
    ) -> Result<(), BusError> {
        let (pool, item) = (pool::parses(parser), item_id(task, step));
        let on = WaitedOn::Parser {
            parser: parser.to_string(),
        };
        let g = GiveUpParse {
            task,
            step,
            parser,
            item: StepItem {
                pool: &pool,
                id: &item,
            },
            kept: Lost {
                piece: format!("the parse of step {step}"),
                taker: format!("a parser of type {parser}"),
                at: format!("by parser {parser}"),
                worker: ("parser", "record"),
                open_on: on.clone(),
                lost_on: on,
            }
            .failures()
            .map(|failure| ParseRecord {
                step_id: step,
                parser: parser.to_string(),
                instance: None,
                artifacts: Vec::new(),
                duration_ms: None,
                failure: Some(failure),
            }),
            now_ms,
        };
        if let Some(at) = self.backend.give_up_parse(&g).await? {
            let message = g.kept.at(at).failure.as_ref().map(|f| f.message.as_str());
            tracing::info!(task_id = %task, step_id = step, parser, message, "parse given up");
        }
        Ok(())
    }

    /// Step `step` won: win the task if it is the first, setting the parses `conversions` name of
    /// its document.
    async fn won(
        &self,
        spec: &TaskSpec,
        plan: &Plan,
        step: &Step,
        o: &StepRecord,
        conversions: &[Conversion],
        now_ms: u64,
    ) -> Result<(), BusError> {
        // A step with parsers' shares stored their document (`decide::delivered`).
        let parses = match &o.document {
            Some(document) => parse_offers(spec, o, document, conversions),
            None => Vec::new(),
        };
        let (pool, item) = (pool::steps(&step.scraper), item_id(spec.id, step.id));
        let win = Win {
            record: o,
            item: StepItem {
                pool: &pool,
                id: &item,
            },
            parses: &parses,
            now_ms,
        };
        let Some(r) = self.backend.won(&win).await? else {
            self.gone(o, Some(step), Some(&spec.country), now_ms).await;
            return Ok(());
        };
        let mut traces = Traces {
            now_ms,
            ..Traces::default()
        };
        // Only a whole page teaches later tasks anything.
        if r.first && o.whole() {
            observe(o, Some(step), Some(&spec.country), now_ms, &mut traces);
            success_traces(plan, step, o, r.won, now_ms, &mut traces);
            if o.state == RouteState::Session
                && let Some(session) = step.route.session().filter(|s| !s.proven)
            {
                traces.prove_session =
                    Some((plan.site.origin.clone(), session.storage_key.clone()));
            }
        }
        if r.first && r.won {
            tracing::info!(task_id = %spec.id, kind = o.scraper.as_str(), step_id = o.step_id, parses = parses.len(), total_ms = o.timings.total_ms, "step won its task");
        }
        self.leave(traces).await;
        Ok(())
    }

    async fn failed(
        &self,
        spec: &TaskSpec,
        plan: &Plan,
        step: &Step,
        o: &StepRecord,
        now_ms: u64,
    ) -> Result<(), BusError> {
        let failure = o
            .failure
            .clone()
            .unwrap_or_else(|| Failure::internal("step reported no failure detail"));
        // A session the step left dead leaves the pool with the failure's record, in the same
        // write.
        let dead = step
            .route
            .session()
            .filter(|_| ends::of(&failure).kills_session)
            .map(|s| s.storage_key.as_str());
        let (pool, item) = (pool::steps(&step.scraper), item_id(spec.id, step.id));
        let item = StepItem {
            pool: &pool,
            id: &item,
        };
        let Some(first) = self
            .backend
            .failed(o, item, &failure, plan, dead, now_ms)
            .await?
        else {
            self.gone(o, Some(step), Some(&spec.country), now_ms).await;
            return Ok(());
        };
        if first {
            tracing::debug!(task_id = %spec.id, step_id = o.step_id, "step failed: task handed back");
            let mut traces = Traces {
                now_ms,
                ..Traces::default()
            };
            observe(o, Some(step), Some(&spec.country), now_ms, &mut traces);
            self.leave(traces).await;
        }
        Ok(())
    }

    /// What a task that is not set to end was still waiting on, said for its failure.
    async fn pending(
        &self,
        snapshot: &TaskSnapshot,
        task_item: Option<ItemState>,
    ) -> (WaitedOn, String) {
        let id = snapshot.spec.id;
        if snapshot.plan.is_none() {
            let what = match task_item {
                Some(ItemState::Open) => "before a planner took it",
                Some(ItemState::Claimed) => "while a planner was planning it",
                Some(ItemState::Absent) | None => "before it was planned",
            };
            return (WaitedOn::Planner, what.to_string());
        }
        match task_item {
            Some(ItemState::Open) => {
                return (
                    WaitedOn::Planner,
                    "after it was handed back, before a planner took it again".to_string(),
                );
            }
            Some(ItemState::Claimed) => {
                return (
                    WaitedOn::Planner,
                    "while a planner was weighing it".to_string(),
                );
            }
            Some(ItemState::Absent) | None => {}
        }
        let mut said = Vec::new();
        let mut waited = None;
        if snapshot.winner.is_some() {
            let out: Vec<&ParseSpec> = snapshot
                .parses
                .iter()
                .filter(|p| p.record.is_none())
                .map(|p| &p.spec)
                .collect();
            let items: Vec<(StepId, String, String)> = out
                .iter()
                .map(|p| (p.step_id, pool::parses(&p.parser), item_id(id, p.step_id)))
                .collect();
            let states = self.states_of(id, &items).await;
            for (parse, at) in out.into_iter().zip(states) {
                let (step, parser) = (parse.step_id, &parse.parser);
                said.push(match at {
                    Ok(ItemState::Open) => {
                        format!("the parse of step {step} waiting for a parser of type {parser}")
                    }
                    Ok(ItemState::Claimed) => {
                        format!("the parse of step {step} running on parser {parser}")
                    }
                    Ok(ItemState::Absent) => format!(
                        "the parse of step {step} by parser {parser} done without its record reaching the task"
                    ),
                    Err(why) => format!("the parse of step {step} by parser {parser} ({why})"),
                });
                waited.get_or_insert(WaitedOn::Parser {
                    parser: parser.clone(),
                });
            }
        } else if let Some(plan) = &snapshot.plan {
            for (id, at) in self.in_pool(id, snapshot).await {
                let Some(step) = plan.step(id) else {
                    continue;
                };
                let kind = step.scraper.clone();
                let (on, what) = match at {
                    Ok(ItemState::Open) => (
                        WaitedOn::Scraper {
                            scraper: kind.clone(),
                        },
                        format!("step {id} waiting for a scraper of kind {kind}"),
                    ),
                    Ok(ItemState::Claimed) => (
                        WaitedOn::Step {
                            scraper: kind.clone(),
                        },
                        format!("step {id} running on {kind}"),
                    ),
                    Ok(ItemState::Absent) => (
                        WaitedOn::Step {
                            scraper: kind.clone(),
                        },
                        format!("step {id} on {kind} done without its report reaching the task"),
                    ),
                    Err(why) => (
                        WaitedOn::Step {
                            scraper: kind.clone(),
                        },
                        format!("step {id} on {kind} ({why})"),
                    ),
                };
                waited.get_or_insert(on);
                said.push(what);
            }
        }
        match waited {
            Some(on) => (on, format!("with {}", said.join(", "))),
            None if snapshot.winner.is_some() => (
                WaitedOn::Planner,
                "with its winning step and its parses recorded, before a planner ended it"
                    .to_string(),
            ),
            None => (
                WaitedOn::Planner,
                "with its steps ended and none set after them".to_string(),
            ),
        }
    }

    /// Where each of `items` stands, in their order: for those of a pool that cannot be read, why.
    async fn states_of(
        &self,
        id: TaskId,
        items: &[(StepId, String, String)],
    ) -> Vec<Result<ItemState, String>> {
        let mut out: Vec<Option<Result<ItemState, String>>> = vec![None; items.len()];
        let mut pools: Vec<&str> = items.iter().map(|(_, pool, _)| pool.as_str()).collect();
        pools.sort_unstable();
        pools.dedup();
        for name in pools {
            let at: Vec<usize> = (0..items.len()).filter(|i| items[*i].1 == name).collect();
            let ids: Vec<String> = at.iter().map(|i| items[*i].2.clone()).collect();
            match self.backend.states(name, &ids).await {
                Ok(states) => {
                    for (i, state) in at.into_iter().zip(states) {
                        out[i] = Some(Ok(state));
                    }
                }
                Err(err) => {
                    tracing::error!(task_id = %id, pool = name, error = %chain(&err), "a pool was not read: its items' states are unknown");
                    let why = format!("the pool {name} was not read: {}", chain(&err));
                    for i in at {
                        out[i] = Some(Err(why.clone()));
                    }
                }
            }
        }
        out.into_iter()
            .map(|state| state.unwrap_or_else(|| Err("its pool did not say".to_string())))
            .collect()
    }

    /// A report for a task that is gone: only what it says about the seed and the site is left.
    async fn gone(&self, o: &StepRecord, step: Option<&Step>, country: Option<&str>, now_ms: u64) {
        let mut traces = Traces {
            now_ms,
            ..Traces::default()
        };
        observe(o, step, country, now_ms, &mut traces);
        self.leave(traces).await;
    }

    async fn leave(&self, traces: Traces) {
        if traces.is_empty() {
            return;
        }
        if let Err(err) = self.backend.leave(traces).await {
            tracing::error!(error = %chain(&err), "what a step left beyond its task was not kept");
        }
    }
}

/// A piece of a task's work (a step, a parse) given up at its lease's end, as its failure tells it.
struct Lost<'a> {
    /// The piece: `step 3`, `the parse of step 3`.
    piece: String,
    /// What takes it from its pool: `a scraper of kind light`.
    taker: String,
    /// Where it ran: `on light`, `by parser markdown`.
    at: String,
    /// What ran it, and what it sends back: (`scraper`, `report`).
    worker: (&'a str, &'a str),
    /// What a piece nobody took waited on.
    open_on: WaitedOn,
    /// What a piece lost after it was taken waited on.
    lost_on: WaitedOn,
}

impl Lost<'_> {
    /// Its failure, by where its item stood.
    fn failures(self) -> ByPlace<Failure> {
        let (worker, report) = self.worker;
        let lost = |what: String| {
            Failure::new(
                FailureReason::Lost,
                format!("{} {}: {what}", self.piece, self.at),
            )
            .waiting_on(self.lost_on.clone())
        };
        ByPlace {
            open: Failure::new(
                FailureReason::NotTaken,
                format!(
                    "{} was not taken by {} before its deadline",
                    self.piece, self.taker
                ),
            )
            .waiting_on(self.open_on.clone()),
            claimed: lost(format!(
                "its {worker} did not report by the end of its lease; it stopped or lost its connection"
            )),
            absent: lost(format!(
                "it left its pool without its {report} reaching the task"
            )),
        }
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

/// The task's steps that have not reported and were not given up, with their pools.
fn unreported(snapshot: &TaskSnapshot) -> Vec<(StepId, String)> {
    let Some(plan) = &snapshot.plan else {
        return Vec::new();
    };
    plan.steps
        .iter()
        .filter(|step| !snapshot.attempts.iter().any(|a| a.step_id == step.id))
        .filter(|step| !snapshot.given_up.iter().any(|g| g.step_id == step.id))
        .map(|step| (step.id, pool::steps(&step.scraper)))
        .collect()
}

/// What a step says beyond its task.
fn observe(
    o: &StepRecord,
    step: Option<&Step>,
    country: Option<&str>,
    now_ms: u64,
    traces: &mut Traces,
) {
    // The plan says which seed and group the step went out through.
    let seed = step
        .and_then(|s| s.proxy.as_ref())
        .filter(|p| Some(&p.id) == o.proxy_id.as_ref());
    traces.learn = learning::counted(
        o,
        step.map(|s| s.class),
        country,
        seed.map(ProxyRef::group_key).as_ref(),
    );
    if o.canceled() {
        return;
    }
    if let Some(proxy) = &o.proxy_id
        && let Some(mark) = StepMark::of(o, now_ms)
    {
        let group = seed.map(ProxyRef::group_key);
        traces.mark = Some((proxy.clone(), group, o.site.origin.clone(), mark));
    }
}

/// What a success teaches the planner for later tasks.
fn success_traces(
    plan: &Plan,
    step: &Step,
    o: &StepRecord,
    won: bool,
    now_ms: u64,
    traces: &mut Traces,
) {
    if let Some(proxy) = &step.proxy {
        traces.exit = Some(ExitUse {
            scraper: step.scraper.clone(),
            site: plan.site.clone(),
            proxy: proxy.clone(),
            captured_session: o.session_captured.clone().filter(|_| won),
            started_at_ms: now_ms.saturating_sub(o.timings.total_ms),
        });
    }
}
