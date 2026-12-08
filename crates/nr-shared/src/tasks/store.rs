//! Storage interface for tasks: live data, pools, timetable entries and task signals.

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::context::{StepStart, TaskContext};
use super::due::{SyncDue, TaskDue};
use super::items::{ParseOffer, StepOffer};
use super::snapshot::{Counters, TaskSnapshot};
use crate::cancel::CancelSignal;
use crate::learning::Counted;
use crate::model::{
    ChildEnd, Failure, GroupKey, LiveState, ParseRecord, ParseSpec, Plan, ProxyRef, ScrapeJob,
    ScraperKind, SessionRef, SiteKeys, StepId, StepRecord, TaskEnded, TaskId, TaskResult, TaskSpec,
};
use crate::pool::{Claimed, ItemState, PoolStore};
use crate::proxy_pool::{StepMark, TokenDrop};
use crate::stores::{BusError, Changes};

/// The exit a successful step went through, to remember for the site's kind and, when the step won
/// its task, for the session it captured.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitUse {
    /// The step's scraper kind.
    pub scraper: ScraperKind,
    /// The site the step was on.
    pub site: SiteKeys,
    /// The exit it went through, a rotating seed's with the site token it was given
    /// ([`ProxyRef::token`]), whose window the exit is kept for.
    pub proxy: ProxyRef,
    /// The winner's captured session.
    pub captured_session: Option<SessionRef>,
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

/// A parent's turn ([`TaskStore::turn`]).
#[derive(Debug, Clone, Copy)]
pub struct Turn<'a> {
    /// The parent's plan, whole (its notes).
    pub plan: &'a Plan,
    /// The parent's state to keep ([`fields::PARENT_STATE`](super::fields::PARENT_STATE)), JSON.
    pub state: &'a str,
    /// The parent's counters as the planner read them.
    pub read: Counters,
    /// How many of its children's ends the planner read ([`TaskSnapshot::child_ends`]): the first
    /// that many in the order they came, which the write takes out.
    pub heard: usize,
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
    /// A closed parent's plan, whose last note is its closing words, kept in the same write.
    pub plan: Option<&'a Plan>,
    /// The task's counters as the planner read them, the write made only while they are still so;
    /// a parent's close (`plan` given) is refused only when its plan was written since, whatever
    /// handed it back, as its turn is.
    pub read: Option<Counters>,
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
    /// The storage key of the session the step left dead ([`super::ends::session_dies`]), which
    /// leaves its site's sessions with the step's first report.
    pub dead_session: Option<&'a str>,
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

/// What is kept of a step given up at its lease's end, by where its item stands in its pool.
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
    /// The site token of the rotating seed the step went out through, which its end drops
    /// ([`super::ends::site_token_drop`]).
    pub drop_token: Option<TokenDrop>,
    /// (origin, storage key) of a session a user step got a whole page with
    /// ([`crate::sessions::SessionStore::prove`]).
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
            && self.drop_token.is_none()
            && self.prove_session.is_none()
    }
}

/// A task set to end is in Postgres ([`TaskStore::stored`]).
#[derive(Debug, Clone, Copy)]
pub struct Stored<'a> {
    /// The task.
    pub task: TaskId,
    /// What is announced of the task's end; none for a task with no address, which is no site's
    /// task ([`TaskEnded::of`]).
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
    /// A crawl's or a map's child:, recorded in the parent ([`fields::CHILD_END`](super::fields::CHILD_END), its traffic
    /// added to the parent's) and the parent handed back.
    pub child_end: Option<(TaskId, &'a ChildEnd)>,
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
    /// without the deadline that ends it. A task made with
    /// `parses` (a parse task's, of its uploaded file) is made `running`
    /// with them set as a win sets its parses (each kept in the task, its
    /// item in its pool), and with no item in the task pool: their records
    /// hand it back.
    async fn create(
        &self,
        spec: &TaskSpec,
        parses: &[ParseOffer],
        now_ms: u64,
    ) -> Result<(), BusError>;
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
    /// A parent's turn in one atomic write: refused ([`Once::Gone`] / [`Once::Before`]) once the
    /// parent is gone, set to end or its plan written since `turn.read`; else written, taking out
    /// the children's ends the planner read ([`Turn::heard`]) and keeping those that came since,
    /// and the parent set in the task pool again when it was handed back since.
    async fn turn(&self, id: TaskId, turn: &Turn<'_>) -> Result<Once, BusError>;
    /// The planner's plan in one atomic write.
    async fn planned(&self, id: TaskId, write: &PlanWrite<'_>) -> Result<Once, BusError>;
    /// A planner with nothing to write lets the task go, in one atomic write that writes nothing
    /// of it, checked like [`TaskStore::planned`] against `read`: once the task is gone its item
    /// leaves the task pool ([`Once::Gone`]); set to end or its plan written since, the item is
    /// left as it is ([`Once::Before`]); handed back since, the item is set open again
    /// ([`Once::Before`]); else the item leaves the task pool ([`Once::Now`]).
    async fn release(&self, id: TaskId, read: Counters, at_ms: u64) -> Result<Once, BusError>;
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
    /// Give a step up that has not settled ([`GiveUp`]), unless the task is set to end or won (the
    /// win cancelled every other step).
    async fn give_up(
        &self,
        id: TaskId,
        give_up: &GiveUp<'_>,
    ) -> Result<Option<ItemState>, BusError>;
    /// A parse's parser reported.
    async fn parsed(&self, end: &ParseEnd<'_>) -> Result<Once, BusError>;
    /// The task's deadline fell due.
    async fn deadline(&self, id: TaskId, now_ms: u64) -> Result<Once, BusError>;
    /// The store of a task set to end fell due ([`super::TaskDue::Store`]).
    async fn store_due(&self, id: TaskId, now_ms: u64) -> Result<(), BusError>;
    /// A crawl's pace fell due ([`super::TaskDue::Pace`]).
    async fn pace(&self, id: TaskId, now_ms: u64) -> Result<Once, BusError>;
    /// Leave what a finished step says beyond its task, all at once.
    async fn leave(&self, traces: Traces) -> Result<(), BusError>;

    // ---- the scrapers and parsers

    /// The steps and parses to stop, as they are heard, until `shutdown` ([`crate::stores::Heard`]: a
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
    /// its pool and its job with it, no longer running through its seed, and dropping the site
    /// token its end drops (`drop`, [`super::ends::site_token_drop`]), in one atomic write.
    async fn background_reported(
        &self,
        record: &StepRecord,
        item: StepItem<'_>,
        drop: Option<&TokenDrop>,
    ) -> Result<(), BusError>;
    /// The record of a background step, once it reported.
    async fn background_result(&self, job_id: TaskId) -> Result<Option<StepRecord>, BusError>;
    /// The ids of the background steps that reported.
    fn background_results(&self, shutdown: CancellationToken) -> Changes<TaskId>;
    /// Take background step `job_id`'s item out of its pool, and its job with it, no longer running
    /// through its seed.
    async fn remove_background(&self, job_id: TaskId, item: StepItem<'_>) -> Result<(), BusError>;
}
