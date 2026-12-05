//! Storage interface for tasks: live data, pools, timetable entries and task signals.

use std::collections::HashMap;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::context::{StepStart, TaskContext};
use super::due::{SyncDue, TaskDue};
use super::items::{ParseOffer, StepOffer};
use crate::bus::{BusError, Changes};
use crate::cancel::CancelSignal;
use crate::learning::Counted;
use crate::model::{
    ChildEnd, Failure, GivenUpStep, GroupKey, LiveState, ParseRecord, ParseSpec, Plan, ProxyRef,
    ScrapeJob, ScraperKind, SessionRef, SiteKeys, StepId, StepRecord, TaskEnded, TaskId,
    TaskResult, TaskSpec,
};
use crate::pool::{Claimed, ItemState, PoolStore};
use crate::proxy_pool::StepMark;

/// Everything a task has accumulated in its live data so far.
#[derive(Debug, Clone)]
pub struct TaskSnapshot {
    /// The request as accepted.
    pub spec: TaskSpec,
    /// Where the task stands in its live data, when it holds that.
    pub status: Option<LiveState>,
    /// The plan (in the live data it still carries the proxy URLs the scrapers need).
    pub plan: Option<Plan>,
    /// How many times the planner wrote the plan ([`fields::PLANNED`]): 0 before any.
    pub planned: u64,
    /// How many times the task was handed back ([`fields::ENDS`]).
    pub ends: u64,
    /// The task's result, once it is set to end.
    pub result: Option<TaskResult>,
    /// The record of every step that reported, ordered by step id.
    pub attempts: Vec<StepRecord>,
    /// Every step given up without a record, ordered by step id.
    pub given_up: Vec<GivenUpStep>,
    /// The step its scraper told late ([`fields::LATE`]).
    pub late: Option<StepId>,
    /// The step that won the task ([`fields::WINNER`]).
    pub winner: Option<StepId>,
    /// Every parse the win set, with its record once it has one, ordered by step and parser type.
    pub parses: Vec<Parse>,
    /// The task's deadline fell due ([`fields::DEADLINE`]).
    pub deadline_passed: bool,
    /// The bytes the task's steps reported they sent and received through the exits
    /// ([`fields::TRAFFIC`]).
    pub traffic_bytes: u64,
    /// A crawl's or a map's: the ends of its children not heard yet, in the order they came
    /// ([`fields::CHILD_END`]).
    pub child_ends: Vec<ChildEnd>,
    /// A parent's: its state as its last turn kept it (JSON, its module's own;
    /// [`fields::PARENT_STATE`]).
    pub parent_state: Option<String>,
    /// A follower's: the task it follows, its leader ([`fields::LEADER`]; [`super::follow_key`]).
    pub leader: Option<TaskId>,
    /// A follower's: the address its leader's page replied at ([`fields::REPLIED`]), set with the
    /// result its leader's store gives it.
    pub replied: Option<String>,
    /// A leader's: the tasks that follow it, each made while it was open ([`fields::FOLLOWER`]), by
    /// id.
    pub followers: Vec<Follower>,
}

/// A task that follows another, its leader, as the leader holds it ([`TaskSnapshot::followers`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Follower {
    /// The follower's id.
    pub id: TaskId,
    /// When the planner made it (unix ms, its [`TaskSpec::created_at_ms`]): its time is reckoned
    /// from it.
    pub created_at_ms: u64,
}

impl TaskSnapshot {
    /// The counters the planner's writes are checked against, as read.
    pub fn counters(&self) -> Counters {
        Counters {
            planned: self.planned,
            ends: self.ends,
        }
    }

    /// The address the task's page replied at.
    pub fn replied_url(&self) -> Option<&str> {
        let won = self.winner.and_then(|won| {
            let step = self.attempts.iter().find(|a| a.step_id == won)?;
            Some(step.url.as_str())
        });
        won.or(self.replied.as_deref())
    }
}

/// The counters a planner read of a task ([`TaskSnapshot::counters`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counters {
    /// [`fields::PLANNED`]: how many times the plan was written.
    pub planned: u64,
    /// [`fields::ENDS`]: how many times the task was handed back.
    pub ends: u64,
}

/// A parse a step's win set ([`fields::PARSE`]), with its record ([`fields::PARSED`]) once it has
/// one.
#[derive(Debug, Clone)]
pub struct Parse {
    /// What the parse is.
    pub spec: ParseSpec,
    /// Its parser's report, or its being given up.
    pub record: Option<ParseRecord>,
}

/// The exit a successful step went through, to remember for the site's kind and, when the step won
/// its task, for the session it captured.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitUse {
    /// The step's scraper kind.
    pub scraper: ScraperKind,
    /// The site the step was on.
    pub site: SiteKeys,
    /// The exit it went through.
    pub proxy: ProxyRef,
    /// The winner's captured session.
    pub captured_session: Option<SessionRef>,
    /// When the request started (a rotating token's sticky window starts with it).
    pub started_at_ms: u64,
}

/// A task as a step's lease end reads it: one read.
#[derive(Debug, Clone)]
pub struct LiveTask {
    /// The request as accepted.
    pub spec: TaskSpec,
    /// The plan, once the planner wrote one.
    pub plan: Option<Plan>,
    /// Whether the task is set to end.
    pub has_result: bool,
}

/// A task a planner claimed, with what the claim read of it.
#[derive(Debug, Clone)]
pub struct PickedTask {
    /// The task's id.
    pub id: TaskId,
    /// The task whole, `None` once it is gone.
    pub task: Option<TaskSnapshot>,
}

/// A step a scraper claimed: its job, built from its task as the claim read it
/// ([`super::items::picked_step`]; a background step's is its own), and what the claim read of its
/// task.
#[derive(Debug, Clone)]
pub struct PickedStep {
    /// The step's job.
    pub job: ScrapeJob,
    /// What the claim read of the step's task.
    pub start: StepStart,
}

/// A parse a parser claimed, built from its task as the claim read it
/// ([`super::items::picked_parse`]).
#[derive(Debug, Clone)]
pub struct PickedParse {
    /// What the parse is: the document to read and the formats to make.
    pub spec: ParseSpec,
    /// What the user requested of its task.
    pub context: TaskContext,
    /// Its task ended before it started: the parse is not to be made.
    pub canceled: bool,
}

/// What a set-once write found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Once {
    /// The task is gone: nothing was written.
    Gone,
    /// Done before, or no longer to be done: nothing was written.
    Before,
    /// This call did it.
    Now,
}

/// The planner's write of the plan ([`TaskStore::planned`]).
#[derive(Debug, Clone)]
pub struct PlanWrite<'a> {
    /// The plan to store, whole.
    pub plan: &'a Plan,
    /// The task's counters as the planner read them: the write is made only while they are still
    /// so.
    pub read: Counters,
    /// When the write is made (unix ms).
    pub at_ms: u64,
    /// The steps added, to set in their pools; each step's lease end goes in the timetable
    /// (`super::due`).
    pub offers: Vec<StepOffer>,
    /// The seeds the added steps go through, one use each against the site's primary key (rate
    /// limits).
    pub proxies: Vec<&'a ProxyRef>,
}

/// A crawl's or a map's turn ([`TaskStore::turn`]).
#[derive(Debug, Clone, Copy)]
pub struct Turn<'a> {
    /// The parent's plan, whole (its notes).
    pub plan: &'a Plan,
    /// The parent's state to keep ([`fields::PARENT_STATE`]), JSON.
    pub state: &'a str,
    /// The parent's counters as the planner read them.
    pub read: Counters,
    /// When the write is made (unix ms): the time its children, and the parent set again, are
    /// offered at.
    pub at_ms: u64,
    /// The children it makes: each a scrape whose `parent` is the parent, made live as
    /// [`TaskStore::create`] makes a task, its row in Postgres first.
    pub children: &'a [TaskSpec],
    /// When a crawl's next child is due, which its robots.txt's `Crawl-delay` held back (unix ms).
    pub pace_due_at_ms: Option<u64>,
}

/// The task set to end ([`TaskStore::end`]).
#[derive(Debug, Clone, Copy)]
pub struct End<'a> {
    /// Its result.
    pub result: &'a TaskResult,
    /// A closed crawl's or map's plan, whose last note is its closing words, kept in the same
    /// write.
    pub plan: Option<&'a Plan>,
    /// The task's counters as the planner read them, the write made only while they are still so.
    pub read: Option<Counters>,
    /// The key of the task's request ([`super::follow_key`]; none for a crawl or a map).
    pub follow: Option<&'a str>,
    /// When it is set to end (unix ms): its store is due [`super::STORE_WITHIN_MS`] after.
    pub now_ms: u64,
}

/// What setting a task to end did.
#[derive(Debug, Clone)]
pub enum Ending {
    /// The task is gone: nothing was written.
    Gone,
    /// What the planner read is no longer so.
    Refused,
    /// The task is set to end, with everything it holds now.
    Ended {
        /// This call set it (else it was set before, with the result it holds).
        now: bool,
        /// The task whole, as it is set to end.
        snapshot: Box<TaskSnapshot>,
    },
}

/// A step's own item in its pool, or a parse's in its parser's.
#[derive(Debug, Clone, Copy)]
pub struct StepItem<'a> {
    /// The pool's name.
    pub pool: &'a str,
    /// The item's id in it.
    pub id: &'a str,
}

/// A step that delivered its whole share ([`TaskStore::won`]), to win its task with if it is the
/// first.
#[derive(Debug, Clone, Copy)]
pub struct Win<'a> {
    /// The step's record.
    pub record: &'a StepRecord,
    /// The step's item, removed from its pool with the report.
    pub item: StepItem<'a>,
    /// The parses the task needs of the step's document, set if it wins.
    pub parses: &'a [ParseOffer],
    /// When the report came (unix ms): when its parses, and the task handed back, are offered.
    pub now_ms: u64,
}

/// What a successful step's report did.
#[derive(Debug, Clone, Copy, Default)]
pub struct WinDone {
    /// The step's first report.
    pub first: bool,
    /// It is the task's winner (now, or by an earlier delivery).
    pub won: bool,
}

/// What is kept of a piece of a task's work (a step, a parse) given up at its lease's end, by where
/// its item stands in its pool.
#[derive(Debug, Clone)]
pub struct ByPlace<T> {
    /// Still open: nobody took it.
    pub open: T,
    /// Claimed by a scraper or parser that did not report.
    pub claimed: T,
    /// Gone from its pool without its report reaching the task.
    pub absent: T,
}

impl<T> ByPlace<T> {
    /// What is kept for an item that stands at `place`.
    pub fn at(&self, place: ItemState) -> &T {
        match place {
            ItemState::Open => &self.open,
            ItemState::Claimed => &self.claimed,
            ItemState::Absent => &self.absent,
        }
    }

    /// Each of them made into what `f` makes of it.
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> ByPlace<U> {
        ByPlace {
            open: f(self.open),
            claimed: f(self.claimed),
            absent: f(self.absent),
        }
    }
}

/// Giving up a step that has not reported: the failure to record, by where its item stands in its
/// pool.
#[derive(Debug, Clone)]
pub struct GiveUp<'a> {
    /// The step to give up.
    pub step: StepId,
    /// Its item in its pool.
    pub item: StepItem<'a>,
    /// The failure to record.
    pub kept: ByPlace<Failure>,
    /// When it is given up (unix ms): when the task handed back is offered.
    pub now_ms: u64,
}

/// A parse's record to keep ([`TaskStore::parsed`]).
#[derive(Debug, Clone, Copy)]
pub struct ParseEnd<'a> {
    /// The parse.
    pub spec: &'a ParseSpec,
    /// Its record.
    pub record: &'a ParseRecord,
    /// Its item in its parser's pool, removed with the record.
    pub item: StepItem<'a>,
    /// When the record came (unix ms): when the task handed back is offered.
    pub now_ms: u64,
}

/// Giving up a parse that has not recorded, at its lease end.
#[derive(Debug, Clone)]
pub struct GiveUpParse<'a> {
    /// The parse's task.
    pub task: TaskId,
    /// The step whose document it parses.
    pub step: StepId,
    /// Its parser type.
    pub parser: &'a str,
    /// Its item in its parser's pool.
    pub item: StepItem<'a>,
    /// The record to keep.
    pub kept: ByPlace<ParseRecord>,
    /// When it is given up (unix ms): when the task handed back is offered.
    pub now_ms: u64,
}

/// What a finished step leaves beyond its task, written after the task's own progress, off its
/// path, all at once.
#[derive(Debug, Clone, Default)]
pub struct Traces {
    /// What the step adds to what is learned ([`crate::learning`]).
    pub learn: Option<Counted>,
    /// (seed, group, origin, mark) on the seed the step went through.
    pub mark: Option<(String, Option<GroupKey>, String, StepMark)>,
    /// The exit a successful step went through, to remember.
    pub exit: Option<ExitUse>,
    /// (origin, storage key) of a session a user step got a whole page with
    /// ([`crate::sessions::HeldSessions::prove`]).
    pub prove_session: Option<(String, String)>,
    /// When they are left (unix ms): what the marks and the bindings start from.
    pub now_ms: u64,
}

impl Traces {
    /// Whether the step leaves nothing beyond its task.
    pub fn is_empty(&self) -> bool {
        self.learn.is_none()
            && self.mark.is_none()
            && self.exit.is_none()
            && self.prove_session.is_none()
    }
}

/// A task set to end is in Postgres ([`TaskStore::stored`]).
#[derive(Debug, Clone, Copy)]
pub struct Stored<'a> {
    /// The task.
    pub task: TaskId,
    /// What is announced of the task's end; none for a follower, which ran no step and is no site's
    /// task.
    pub ended: Option<&'a TaskEnded>,
    /// Every entry the task may have in the timetable, taken out ([`super::due_entries`]).
    pub dues: &'a [TaskDue],
    /// The task's entry in the remote sync's timetable ([`super::SYNC_TIMETABLE`]), added due at
    /// `at_ms`.
    pub sync: &'a SyncDue,
    /// (planner instance, the answer: the result as Postgres holds it).
    pub answer: Option<(&'a str, &'a TaskResult)>,
    /// The caller read the task live.
    pub live: bool,
    /// A crawl's or a map's child:, recorded in the parent ([`fields::CHILD_END`], its traffic
    /// added to the parent's) and the parent handed back.
    pub child_end: Option<(TaskId, &'a ChildEnd)>,
    /// A leader's: each follower's result ([`super::decide::follows`]), set on each that is live
    /// and not set to end, its store due [`super::STORE_WITHIN_MS`] after `at_ms`, and each offered
    /// in the task pool, a planner's claim of it let go, for a planner to write and store it.
    pub followers: &'a [TaskResult],
    /// The address the leader's page replied at ([`TaskSnapshot::replied_url`]), set on each
    /// follower with its result ([`fields::REPLIED`]).
    pub replied: Option<&'a str>,
    /// When it is stored (unix ms).
    pub at_ms: u64,
}

/// Where task management keeps its tasks: each write one atomic call, as the module says.
#[async_trait]
pub trait TaskStore: Send + Sync + 'static {
    /// The pools the tasks' items are in (what pickers follow and complete).
    fn pool(&self) -> std::sync::Arc<dyn PoolStore>;

    // ---- making a task, and reading it

    /// Record a new task as `todo`, with its expiry, set it in the task
    /// pool for planners (the item carries only the task id) and its
    /// deadline in the timetable: one atomic write, so a task is never live
    /// without the deadline that ends it. A scrape holds the key of its
    /// request ([`super::follow_key`]) by its id, expiring with it, unless
    /// an open task holds it: then it is made that task's follower in the
    /// same write ([`fields::LEADER`], recorded with the leader,
    /// [`fields::FOLLOWER`]), `todo`, its deadline its leader's and expiring
    /// as its leader does, with no item in the task pool and no entry in
    /// the timetable: its leader's store ends it.
    async fn create(&self, spec: &TaskSpec, now_ms: u64) -> Result<(), BusError>;
    /// Where each of `ids` stands in its live data, in their order, in one read.
    async fn statuses(&self, ids: &[TaskId]) -> Result<Vec<Option<LiveState>>, BusError>;
    /// The task's accumulated state in one read, or `None` once it is gone.
    async fn snapshot(&self, id: TaskId) -> Result<Option<TaskSnapshot>, BusError>;
    /// Where each of the pool's `ids` stands now.
    async fn states(&self, pool: &str, ids: &[String]) -> Result<Vec<ItemState>, BusError>;
    /// The answers to the sync requests of the planner `instance`, until `shutdown`.
    fn answers(&self, instance: &str, shutdown: CancellationToken) -> Changes<TaskResult>;

    // ---- picking

    /// Claim up to `max` open tasks of the task pool, reading each task whole with the claim.
    async fn claim_tasks(
        &self,
        max: usize,
        now_ms: u64,
    ) -> Result<Vec<Claimed<PickedTask>>, BusError>;
    /// Claim up to `max` open steps of `pool`, reading each step's task (what builds its job:
    /// [`super::items::picked_step`]) and cancel marker with the claim.
    async fn claim_steps(
        &self,
        pool: &str,
        prefer: &[String],
        max: usize,
        now_ms: u64,
    ) -> Result<Vec<Claimed<PickedStep>>, BusError>;
    /// Claim up to `max` open parses of `pool`, the pool of parser type `parser`, reading each
    /// parse's task (its spec, its plan and the parses it set: what builds the parse,
    /// [`super::items::picked_parse`]) and cancel marker with the claim.
    async fn claim_parses(
        &self,
        pool: &str,
        parser: &str,
        max: usize,
        now_ms: u64,
    ) -> Result<Vec<Claimed<PickedParse>>, BusError>;
    /// What a step of the task reads before it works, in one read.
    async fn step_start(&self, id: TaskId, step: StepId) -> Result<StepStart, BusError>;

    // ---- the state machine

    /// The task, or `None` once it is gone.
    async fn task(&self, id: TaskId) -> Result<Option<LiveTask>, BusError>;
    /// A crawl's or map's turn in one atomic write, checked like [`TaskStore::planned`]
    /// ([`Once::Gone`] / [`Once::Before`]).
    async fn turn(&self, id: TaskId, turn: &Turn<'_>) -> Result<Once, BusError>;
    /// The planner's plan in one atomic write.
    async fn planned(&self, id: TaskId, write: &PlanWrite<'_>) -> Result<Once, BusError>;
    /// Sets the task to end with `end.result` in one atomic write.
    async fn end(&self, end: &End<'_>) -> Result<Ending, BusError>;
    /// Step `step` of the task is late.
    async fn late(&self, id: TaskId, step: StepId, at_ms: u64) -> Result<bool, BusError>;
    /// A step delivered its whole share.
    async fn won(&self, win: &Win<'_>) -> Result<Option<WinDone>, BusError>;
    /// A step failed: take its item out of its pool and.
    async fn failed(
        &self,
        record: &StepRecord,
        item: StepItem<'_>,
        failure: &Failure,
        plan: &Plan,
        dead_session: Option<&str>,
        now_ms: u64,
    ) -> Result<Option<bool>, BusError>;
    /// Give a step up that has not settled ([`GiveUp`]), unless the task is set to end or the step
    /// won.
    async fn give_up(
        &self,
        id: TaskId,
        give_up: &GiveUp<'_>,
    ) -> Result<Option<ItemState>, BusError>;
    /// A parse's parser reported.
    async fn parsed(&self, end: &ParseEnd<'_>) -> Result<Once, BusError>;
    /// Give a parse up that has no record ([`GiveUpParse`]), unless the task is set to end.
    async fn give_up_parse(&self, give_up: &GiveUpParse<'_>)
    -> Result<Option<ItemState>, BusError>;
    /// The task's deadline fell due.
    async fn deadline(&self, id: TaskId, now_ms: u64) -> Result<Once, BusError>;
    /// The store of a task set to end fell due ([`super::TaskDue::Store`]).
    async fn store_due(&self, id: TaskId, now_ms: u64) -> Result<(), BusError>;
    /// A crawl's pace fell due ([`super::TaskDue::Pace`]).
    async fn pace(&self, id: TaskId, now_ms: u64) -> Result<Once, BusError>;
    /// Leave what a finished step says beyond its task, all at once.
    async fn leave(&self, traces: Traces) -> Result<(), BusError>;

    // ---- the scrapers and parsers

    /// The steps and parses to stop, as they are heard, until `shutdown` ([`crate::bus::Heard`]: a
    /// signal published while the subscription was down is missed; [`TaskStore::stopped`] tells
    /// them).
    fn cancels(&self, shutdown: CancellationToken) -> Changes<CancelSignal>;
    /// Of each step or parse in `running`, whether it is to stop.
    async fn stopped(&self, running: &[CancelSignal]) -> Result<Vec<bool>, BusError>;

    // ---- storing

    /// The task set to end is in Postgres.
    async fn stored(&self, stored: &Stored<'_>) -> Result<(), BusError>;
    /// Every task that ended (once Postgres holds it).
    fn ended(&self, shutdown: CancellationToken) -> Changes<TaskEnded>;

    // ---- background steps (not tasks)

    /// Keep background step `job` (what its claim reads), set its `item` in its pool at `at_ms`,
    /// untagged, and count it as running through the seed it goes out through (`job.proxy`) from
    /// `now_ms` until its item is taken out, or until its lease end ([`super::lease_end`] of its
    /// deadline), in one atomic write.
    async fn offer_background(
        &self,
        item: StepItem<'_>,
        job: &ScrapeJob,
        at_ms: u64,
        now_ms: u64,
    ) -> Result<bool, BusError>;
    /// Keep a background step's record for whoever set it and announce it, taking its item out of
    /// its pool and its job with it, no longer running through its seed, in one atomic write.
    async fn background_reported(
        &self,
        record: &StepRecord,
        item: StepItem<'_>,
    ) -> Result<(), BusError>;
    /// The record of a background step, once it reported.
    async fn background_result(&self, job_id: TaskId) -> Result<Option<StepRecord>, BusError>;
    /// The ids of the background steps that reported.
    fn background_results(&self, shutdown: CancellationToken) -> Changes<TaskId>;
    /// Take background step `job_id`'s item out of its pool, and its job with it, no longer running
    /// through its seed.
    async fn remove_background(&self, job_id: TaskId, item: StepItem<'_>) -> Result<(), BusError>;
}

/// Names of the bookkeeping fields in the task's live data.
pub mod fields {
    use crate::model::StepId;

    /// Where the task stands (value: its name, `LiveState::as_str`).
    pub const STATUS: &str = "status";
    /// The request as accepted (value: `TaskSpec` JSON).
    pub const SPEC: &str = "spec";
    /// The plan, as the planner's last write stored it (value: `Plan` JSON).
    pub const PLAN: &str = "plan";
    /// The task's result, once it is set to end (value: `TaskResult` JSON).
    pub const RESULT: &str = "result";
    /// The step that won the task (value: its id), set once.
    pub const WINNER: &str = "winner";
    /// Prefix of the per-step record fields (`attempt:<step>`).
    pub const ATTEMPT: &str = "attempt:";
    /// Prefix of the parses the win set (`parse:<parser>`; value: `ParseSpec` JSON).
    pub const PARSE: &str = "parse:";
    /// Prefix of the parses' records (`parsed:<parser>`; value: `ParseRecord` JSON), each set once.
    pub const PARSED: &str = "parsed:";

    /// How many times the planner wrote the plan, each write adding one.
    pub const PLANNED: &str = "p:planned";
    /// How many times the task was handed back: one added by every write that records what happened
    /// to it.
    pub const ENDS: &str = "p:ends";
    /// Set once the task's deadline fell due.
    pub const DEADLINE: &str = "p:deadline";
    /// The bytes the task's steps reported they sent and received through the exits, each step's
    /// added with its first report.
    pub const TRAFFIC: &str = "traffic";
    /// A parent's: its state, as its last turn kept it.
    pub const PARENT_STATE: &str = "parent_state";
    /// A crawl's or a map's: how many of its children ended, each end numbered by it
    /// ([`CHILD_END`]).
    pub const CHILDREN_ENDED: &str = "c:ended";
    /// Prefix of a crawl's or a map's children's ends not heard yet (`c:end:<n>`, numbered by
    /// [`CHILDREN_ENDED`] from 1; value: `ChildEnd` JSON), each set by the write that stores the
    /// child and taken out by the parent's next turn.
    pub const CHILD_END: &str = "c:end:";
    /// A follower's: the task it follows, its leader (value: the leader's id), set by the write
    /// that makes it.
    pub const LEADER: &str = "p:leader";
    /// A follower's: its deadline, its leader's (value: unix ms), set by the write that makes it.
    pub const LEADER_DEADLINE: &str = "p:leader_deadline";
    /// Prefix of a leader's followers, each set by the write that makes it.
    pub const FOLLOWER: &str = "p:follower:";
    /// A follower's: the address its leader's page replied at, set with its result by its leader's
    /// store ([`super::TaskSnapshot::replied`]).
    pub const REPLIED: &str = "p:replied";
    /// The step its scraper told late ([`crate::model::Step::late_after_ms`]), set once.
    pub const LATE: &str = "p:late";
    /// Prefix of the fields recording each step the planner's write set in its pool.
    pub const ITEM: &str = "p:item:";
    /// Prefix of the fields recording each parse the win set in its pool.
    pub const PARSE_ITEM: &str = "p:parse:";
    /// Prefix of the per-step failure fields: its failure reported, or its being given up.
    pub const FAIL: &str = "p:fail:";

    /// A step's record (value: `StepRecord` JSON).
    pub fn attempt(step: StepId) -> String {
        format!("{ATTEMPT}{step}")
    }

    /// A step set in its pool ([`ITEM`]).
    pub fn item(step: StepId) -> String {
        format!("{ITEM}{step}")
    }

    /// A step's failure ([`FAIL`]).
    pub fn fail(step: StepId) -> String {
        format!("{FAIL}{step}")
    }

    /// The parse of parser type `parser` ([`PARSE`]).
    pub fn parse(parser: &str) -> String {
        format!("{PARSE}{parser}")
    }

    /// The record of the parse of parser type `parser` ([`PARSED`]).
    pub fn parsed(parser: &str) -> String {
        format!("{PARSED}{parser}")
    }

    /// The parse of parser type `parser` set in its pool ([`PARSE_ITEM`]).
    pub fn parse_item(parser: &str) -> String {
        format!("{PARSE_ITEM}{parser}")
    }

    /// A child's end, the `n`th ([`CHILD_END`]).
    pub fn child_end(n: u64) -> String {
        format!("{CHILD_END}{n}")
    }

    /// A follower of the leader ([`FOLLOWER`]).
    pub fn follower(id: crate::model::TaskId) -> String {
        format!("{FOLLOWER}{id}")
    }
}

/// The plan's steps with a failure recorded ([`fields::fail`]) and no record.
///
/// # Errors
/// [`serde_json::Error`] when such a step's recorded failure does not decode.
#[expect(
    clippy::implicit_hasher,
    reason = "a task's fields as every backend reads them, into std's map"
)]
pub fn given_up_steps(
    plan: &Plan,
    attempts: &[StepRecord],
    fields: &HashMap<String, String>,
) -> Result<Vec<GivenUpStep>, serde_json::Error> {
    let mut given_up = Vec::new();
    for step in &plan.steps {
        if attempts.iter().any(|a| a.step_id == step.id) {
            continue;
        }
        if let Some(raw) = fields.get(&self::fields::fail(step.id)) {
            given_up.push(GivenUpStep {
                step_id: step.id,
                failure: serde_json::from_str::<Failure>(raw)?,
            });
        }
    }
    given_up.sort_by_key(|g| g.step_id);
    Ok(given_up)
}

/// The snapshot in a task's live fields, if it still has its spec.
///
/// # Errors
/// [`FieldUnread`], naming the field that does not read, and why.
#[expect(
    clippy::implicit_hasher,
    reason = "a task's fields as every backend reads them, into std's map"
)]
pub fn snapshot_of(
    mut fields: HashMap<String, String>,
) -> Result<Option<TaskSnapshot>, FieldUnread> {
    use self::fields as named;
    let Some(spec) = fields.remove(named::SPEC) else {
        return Ok(None);
    };
    let read = |name: &str, err| FieldUnread::decoding(name, err);
    let mut spec: TaskSpec = serde_json::from_str(&spec).map_err(|e| read(named::SPEC, e))?;
    if let Some(raw) = fields.get(named::LEADER_DEADLINE) {
        spec.deadline_at_ms = raw.parse().map_err(|_| {
            FieldUnread::said(format!("{}: {raw:?} is no time", named::LEADER_DEADLINE))
        })?;
    }
    let plan: Option<Plan> = json(fields.remove(named::PLAN)).map_err(|e| read(named::PLAN, e))?;
    let result: Option<TaskResult> =
        json(fields.remove(named::RESULT)).map_err(|e| read(named::RESULT, e))?;
    let status = fields
        .remove(named::STATUS)
        .map(|raw| {
            LiveState::parse(&raw).ok_or_else(|| {
                FieldUnread::said(format!("{}: {raw:?} is no live state", named::STATUS))
            })
        })
        .transpose()?;
    let mut attempts = Vec::new();
    let mut parses = Vec::new();
    let mut child_ends = Vec::new();
    let mut followers = Vec::new();
    for (name, raw) in &fields {
        if let Some(id) = name.strip_prefix(named::FOLLOWER) {
            let id: TaskId = id
                .parse()
                .map_err(|_| FieldUnread::said(format!("{name}: {id:?} is no task id")))?;
            let created_at_ms = raw
                .parse()
                .map_err(|_| FieldUnread::said(format!("{name}: {raw:?} is no time")))?;
            followers.push(Follower { id, created_at_ms });
        } else if name.starts_with(named::ATTEMPT) {
            let attempt: StepRecord = serde_json::from_str(raw).map_err(|e| read(name, e))?;
            attempts.push(attempt);
        } else if let Some(n) = name.strip_prefix(named::CHILD_END) {
            let n: u64 = n
                .parse()
                .map_err(|_| FieldUnread::said(format!("{name}: {n:?} is no number")))?;
            let end: ChildEnd = serde_json::from_str(raw).map_err(|e| read(name, e))?;
            child_ends.push((n, end));
        } else if let Some(parser) = name.strip_prefix(named::PARSE) {
            let spec: ParseSpec = serde_json::from_str(raw).map_err(|e| read(name, e))?;
            let recorded = named::parsed(parser);
            let record: Option<ParseRecord> = fields
                .get(&recorded)
                .map(|raw| serde_json::from_str(raw))
                .transpose()
                .map_err(|e| read(&recorded, e))?;
            parses.push(Parse { spec, record });
        }
    }
    attempts.sort_by_key(|a| a.step_id);
    child_ends.sort_by_key(|(n, _)| *n);
    followers.sort_by_key(|f| f.id);
    parses.sort_by(|a, b| (a.spec.step_id, &a.spec.parser).cmp(&(b.spec.step_id, &b.spec.parser)));
    let given_up = match &plan {
        Some(plan) => given_up_steps(plan, &attempts, &fields)
            .map_err(|e| FieldUnread::decoding("a step's failure", e))?,
        None => Vec::new(),
    };
    let step = |name: &str| {
        fields
            .get(name)
            .map(|step| {
                step.parse::<StepId>()
                    .map_err(|_| FieldUnread::said(format!("{name}: {step:?} is no step")))
            })
            .transpose()
    };
    let count = |name: &str| {
        counter(fields.get(name).map(String::as_str))
            .map_err(|e| FieldUnread::said(format!("{name}: {e}")))
    };
    let leader = fields
        .get(named::LEADER)
        .map(|raw| {
            raw.parse::<TaskId>()
                .map_err(|_| FieldUnread::said(format!("{}: {raw:?} is no task id", named::LEADER)))
        })
        .transpose()?;
    Ok(Some(TaskSnapshot {
        spec,
        status,
        plan,
        planned: count(named::PLANNED)?,
        ends: count(named::ENDS)?,
        result,
        attempts,
        given_up,
        late: step(named::LATE)?,
        winner: step(named::WINNER)?,
        parses,
        deadline_passed: fields.contains_key(named::DEADLINE),
        traffic_bytes: count(named::TRAFFIC)?,
        child_ends: child_ends.into_iter().map(|(_, end)| end).collect(),
        parent_state: fields.get(named::PARENT_STATE).cloned(),
        leader,
        replied: fields.get(named::REPLIED).cloned(),
        followers,
    }))
}

/// A task's field that does not read ([`snapshot_of`]).
#[derive(Debug, thiserror::Error)]
#[error("{what}")]
pub struct FieldUnread {
    what: String,
    #[source]
    source: Option<serde_json::Error>,
}

impl FieldUnread {
    fn said(what: String) -> Self {
        Self { what, source: None }
    }

    fn decoding(name: &str, err: serde_json::Error) -> Self {
        Self {
            what: format!("{name}: does not decode"),
            source: Some(err),
        }
    }
}

/// A counter field's value: absent, 0; one that is not a count is the error.
///
/// # Errors
/// A message quoting the value when it is not a whole number: `"…" is no count`.
pub fn counter(raw: Option<&str>) -> Result<u64, String> {
    match raw {
        None => Ok(0),
        Some(n) => n.parse().map_err(|_| format!("{n:?} is no count")),
    }
}

pub(crate) fn json<T: serde::de::DeserializeOwned>(
    raw: Option<String>,
) -> Result<Option<T>, serde_json::Error> {
    raw.map(|r| serde_json::from_str(&r)).transpose()
}

#[cfg(test)]
#[path = "../../tests/unit/tasks/store.rs"]
mod tests;
