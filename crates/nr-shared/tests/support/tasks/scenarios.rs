//! The task, step and parse state machine as one table of scenarios, run
//! against both backends through [`Tasks`]: the in-memory one on every
//! test run (`tests/unit/tasks/mod.rs`), the Valkey one, whose writes are
//! scripts on the server, as ignored live tests (`tests/live/tasks/mod.rs`).
//! Both run the same table, so the Lua and the Rust are held to the same
//! behaviour.
//!
//! The planner is played by a stand-in ([`weigh`]) that decides only by
//! the rules task management gives it ([`decide`]): it ends a task its
//! winner's parses all recorded, one what its routes showed ends, and one
//! whose deadline passed, and otherwise writes the plan with the routes a
//! scenario gives it. Which route comes next, and when none is left, are
//! the planner's own and not played here.
//!
//! Nothing waits on time: every call is given its `now_ms`.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;

use super::decide::Won;
use super::items::sample::{first_routes, plan, spec};
use super::*;
use crate::model::made_up_formats::{PAGE, TEXT_A, TEXT_B};
use crate::model::made_up_kinds::{heavy_a, light_a};
use crate::model::{
    Artifact, ChildEnd, CrawlSpec, Ended, LiveState, ProxyKind, ProxyRef, Reach, ScraperKind,
    SitemapUse, StoredDocument, TaskEnd, TaskTypeSpec, Timings, Verdict,
};
use crate::pool::{PoolStore, Work};
use crate::producer::Assignment;

/// The task's deadline in every scenario.
pub(super) const DEADLINE: u64 = 100_000;

/// A store under test, with what the scenarios observe of it.
#[async_trait]
pub(super) trait Rig: Send + Sync {
    fn tasks(&self) -> &Tasks;
    fn pool(&self) -> Arc<dyn PoolStore>;
    /// Create the task as the planner does.
    async fn create(&self, spec: &TaskSpec);
    /// The task as it is live: what the planner reads of it, and writes to
    /// Postgres; none once it is stored.
    async fn snapshot(&self, id: TaskId) -> Option<TaskSnapshot>;
    /// The steps signalled to stop (a parse by its step), sorted, while the
    /// task is live.
    async fn cancelled(&self, id: TaskId) -> Vec<StepId>;
    /// The timetable, earliest first.
    async fn timetable(&self) -> Vec<(TaskDue, u64)>;
    /// The remote sync's timetable, earliest first.
    async fn sync(&self) -> Vec<(SyncDue, u64)>;
    /// How many steps run through seed `seed` at `now_ms`, as the proxy
    /// pool reads it.
    async fn running(&self, seed: &str, now_ms: u64) -> u64;
    /// After the scenario passed.
    async fn done(&self) {}
}

/// Every scenario, as a test against the rig `$rig` makes (an async fn),
/// with the attributes given.
macro_rules! scenario_tests {
    ($rig:path $(, #[$attr:meta])*) => {
        scenario_tests!(@each $rig, [$(#[$attr])*],
            the_first_whole_success_wins_cancels_its_racers_and_hands_the_task_back,
            a_success_short_of_the_result_is_a_failure,
            a_failed_route_hands_the_task_back_and_the_planner_ends_it,
            the_planners_write_hears_every_end_and_refuses_a_stale_read,
            the_win_cancels_a_step_set_after_the_winner_was_claimed,
            the_requests_own_error_ends_the_task_when_the_planner_weighs_it,
            steps_no_scraper_took_stop_with_the_task_at_its_deadline,
            a_task_no_planner_took_fails_at_its_deadline,
            a_task_a_dead_planner_held_is_offered_again_at_its_deadline,
            a_task_at_its_deadline_ends_and_its_running_step_stops,
            a_step_whose_scraper_died_fails_at_its_lease_end_and_cannot_win,
            a_step_gone_from_its_pool_without_a_report_fails_at_its_lease_end,
            the_sweep_ends_a_task_with_what_it_waited_on,
            a_task_set_to_end_is_ended_once_and_nothing_after_writes_it,
            storing_a_task_sets_its_files_to_sync_at_once,
            a_task_set_to_end_not_stored_is_offered_again_when_its_store_is_due,
            a_task_that_is_gone_is_never_written,
            the_timetable_holds_the_deadline_and_each_set_steps_lease_end,
            a_planning_failure_ends_the_task,
            a_late_step_hands_its_task_back_once,
            a_step_that_settled_is_never_late_nor_one_of_a_task_won_or_set_to_end,
            a_win_sets_its_parses_and_the_task_ends_once_each_recorded,
            a_failed_parse_fails_the_task_with_it,
            a_parse_no_parser_finished_is_given_up_at_its_lease_end,
            the_tasks_end_cancels_the_parses_it_still_has_out,
            a_step_runs_through_its_seed_from_its_set_until_it_ends,
            the_tasks_end_stops_its_steps_running_through_their_seeds,
            a_step_nothing_ends_runs_through_its_seed_until_its_lease_end,
            a_background_step_runs_through_its_seed_until_it_reports_or_leaves,
            a_turn_makes_its_children_live_as_tasks_are_made,
            a_childs_end_reaches_its_parent_and_its_next_turn_hears_it,
            a_parents_end_leaves_its_children_still_open_running_on,
            a_parent_set_to_end_keeps_its_result_whatever_child_ends_after,
            a_crawls_pace_is_one_entry_whose_due_hands_it_back,
            a_same_request_follows_the_open_task_of_it,
            the_leaders_end_lets_its_request_go,
            the_leaders_store_ends_its_followers_with_its_result,
            a_crawls_child_follows_a_scrape_and_a_scrape_a_crawls_child
        );
    };
    (@each $rig:path, $attrs:tt, $($name:ident),*) => {
        $( scenario_tests!(@one $rig, $attrs, $name); )*
    };
    (@one $rig:path, [$($attr:tt)*], $name:ident) => {
        #[tokio::test]
        $($attr)*
        async fn $name() {
            let rig = $rig().await;
            super::scenarios::$name(&rig).await;
            super::scenarios::Rig::done(&rig).await;
        }
    };
}
pub(super) use scenario_tests;

// ---- fixtures ----------------------------------------------------------

/// A task created and planned at 1 s: its first routes, steps 0 (light)
/// and 1 (heavy), set in their pools.
async fn planned(r: &impl Rig) -> TaskSpec {
    let spec = spec(DEADLINE);
    r.create(&spec).await;
    assert_eq!(
        r.tasks()
            .planned(&spec, &first_routes(), 0, Counters::default(), 1_000)
            .await
            .unwrap(),
        Once::Now
    );
    spec
}

/// The last route of [`plan`], step 2 (heavy).
fn last_route() -> Step {
    plan().steps[2].clone()
}

fn kind_of(step: StepId) -> ScraperKind {
    if step == 0 { light_a() } else { heavy_a() }
}

/// What scrapers of `kind` take now.
async fn take(r: &impl Rig, kind: ScraperKind) -> Vec<String> {
    r.tasks()
        .backend
        .claim_steps(&pool::steps(&kind), &[], 10, 0)
        .await
        .unwrap()
        .into_iter()
        .map(|i| i.id)
        .collect()
}

/// What planners take of the task pool now (and hold).
async fn take_tasks(r: &impl Rig) -> usize {
    r.tasks().backend.claim_tasks(10, 0).await.unwrap().len()
}

async fn state_of(r: &impl Rig, spec: &TaskSpec, step: StepId) -> ItemState {
    r.pool()
        .states(&pool::steps(&kind_of(step)), &[item_id(spec.id, step)])
        .await
        .unwrap()[0]
}

async fn task_item(r: &impl Rig, spec: &TaskSpec) -> ItemState {
    r.pool()
        .states(pool::TASKS, &[spec.id.to_string()])
        .await
        .unwrap()[0]
}

/// A step's report: a success with the whole result, unless `failure`.
pub(super) fn report(spec: &TaskSpec, step: StepId, failure: Option<Failure>) -> StepRecord {
    let whole = failure.is_none();
    StepRecord {
        task_id: spec.id,
        step_id: step,
        scraper: kind_of(step),
        instance: String::new(),
        claimed_at_ms: 0,
        url: spec.url.clone(),
        site: plan().site,
        proxy_id: None,
        sticky_session: false,
        state: crate::model::RouteState::Session,
        identity: None,
        http_status: Some(200),
        verdict: whole.then_some(Verdict {
            means: None,
            rule: None,
            vendor: None,
            check: None,
        }),
        failure,
        timings: Timings {
            total_ms: 500,
            ..Timings::default()
        },
        bytes: 1_000,
        traffic_bytes: 0,
        page_opened: false,
        artifacts: if whole {
            vec![Artifact {
                format: TEXT_A.format,
                storage_key: format!("a/20260101/{}/{step}/text-a.txt", spec.id),
                size: 10,
                content_type: TEXT_A.content_type.into(),
            }]
        } else {
            Vec::new()
        },
        document: None,
        session_captured: None,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "a step's failure, as its record holds it"
)]
pub(super) fn fail(reason: FailureReason, message: &str) -> Option<Failure> {
    Some(Failure::new(reason, message))
}

fn blocked() -> Option<Failure> {
    fail(FailureReason::Blocked, "blocked")
}

/// A step's report, read with what a scraper's claim reads of its task.
pub(super) async fn step_finished(r: &impl Rig, o: &StepRecord, now_ms: u64) {
    let start = r
        .tasks()
        .backend
        .step_start(o.task_id, o.step_id)
        .await
        .unwrap();
    r.tasks().step_finished(&start, o, now_ms).await.unwrap();
}

async fn finished(
    r: &impl Rig,
    spec: &TaskSpec,
    step: StepId,
    failure: Option<Failure>,
    now_ms: u64,
) {
    step_finished(r, &report(spec, step, failure), now_ms).await;
}

async fn due(r: &impl Rig, entry: TaskDue, now_ms: u64) {
    r.tasks().run_due(&entry, now_ms).await.unwrap();
}

/// The task as it is live.
async fn live(r: &impl Rig, spec: &TaskSpec) -> TaskSnapshot {
    r.snapshot(spec.id).await.expect("the task is live")
}

/// Each step of the task that failed, with its failure: reported, or
/// given up.
async fn failures(r: &impl Rig, spec: &TaskSpec) -> HashMap<StepId, Failure> {
    let task = live(r, spec).await;
    let reported = task
        .attempts
        .iter()
        .filter_map(|a| Some((a.step_id, a.failure.clone()?)));
    let given_up = task.given_up.iter().map(|g| (g.step_id, g.failure.clone()));
    reported.chain(given_up).collect()
}

/// The scrape leases of step `step` in the timetable.
async fn leases(r: &impl Rig, spec: &TaskSpec, step: StepId) -> Vec<u64> {
    let lease = TaskDue::ScrapeLease {
        task: spec.id,
        step,
    };
    r.timetable()
        .await
        .into_iter()
        .filter(|(d, _)| *d == lease)
        .map(|(_, at)| at)
        .collect()
}

/// The task's stores in the timetable.
async fn stores(r: &impl Rig) -> Vec<(TaskDue, u64)> {
    r.timetable()
        .await
        .into_iter()
        .filter(|(d, _)| matches!(d, TaskDue::Store { .. }))
        .collect()
}

fn error(result: &TaskResult) -> &Failure {
    let (failure, _) = result.failure().expect("a failed task has its failure");
    failure
}

// ---- the planner's part ------------------------------------------------

/// What the planner stand-in did with a task it picked.
#[derive(Debug)]
pub(super) enum Weighed {
    /// The task's item was not open in the task pool.
    NotTaken,
    /// The task is gone.
    Gone,
    /// It wrote the plan: what the write found.
    Planned(Once),
    /// It set the task to end: the task as it is then (what it writes to
    /// Postgres, then stores, [`store`]).
    Ended(Box<TaskSnapshot>),
    /// Its write that ends the task was refused.
    Refused,
}

impl Weighed {
    fn planned(self) -> Once {
        match self {
            Weighed::Planned(once) => once,
            other => panic!("not planned: {other:?}"),
        }
    }

    pub(super) fn ended(self) -> Box<TaskSnapshot> {
        match self {
            Weighed::Ended(task) => task,
            other => panic!("not ended: {other:?}"),
        }
    }
}

/// The result the task is set to end with.
fn held(task: &TaskSnapshot) -> &TaskResult {
    task.result.as_ref().expect("set to end")
}

/// The planner picks the task and weighs it at `now_ms`: it ends it when
/// task management's rules say it ends (a result it holds already, its
/// winner's parses all recorded, what its routes showed, its deadline
/// passed), else writes the plan, adding `add`.
pub(super) async fn weigh(r: &impl Rig, add: &[Step], now_ms: u64) -> Weighed {
    let picked = r.tasks().backend.claim_tasks(10, now_ms).await.unwrap();
    let Some(claimed) = picked.into_iter().next() else {
        return Weighed::NotTaken;
    };
    let Work::Read(PickedTask { task, .. }) = claimed.work else {
        panic!("the task reads")
    };
    let Some(task) = task else {
        r.pool().complete(pool::TASKS, &claimed.id).await.unwrap();
        return Weighed::Gone;
    };
    let won = decide::won(&task, now_ms);
    let failure = match &won {
        Some(_) => None,
        None => decide::ended(&task),
    };
    let ending = match (&task.result, won) {
        (Some(held), _) => Some(held.clone()),
        (None, Some(Won::Done(result))) => Some(*result),
        (None, _) => match failure {
            Some((failure, ended)) => Some(decide::failed(&task.spec, failure, ended, now_ms)),
            None if task.deadline_passed => Some(r.tasks().deadline_failure(&task, now_ms).await),
            None => None,
        },
    };
    match ending {
        Some(result) => end(r, &task, &result, now_ms).await,
        None => Weighed::Planned(write(r, &task, add, now_ms).await),
    }
}

/// The planner's write of the plan on the task as it `read` it: every step
/// that reported or was given up heard, its late step weighed, `add`
/// added.
pub(super) async fn write(r: &impl Rig, read: &TaskSnapshot, add: &[Step], now_ms: u64) -> Once {
    let mut p = read.plan.clone().unwrap_or_else(|| Plan {
        steps: Vec::new(),
        ..plan()
    });
    p.heard = read.attempts.iter().map(|a| a.step_id).collect();
    p.heard.extend(read.given_up.iter().map(|g| g.step_id));
    p.heard.sort_unstable();
    p.late = p.late.or(read.late);
    let from = p.steps.len();
    p.steps.extend(add.iter().cloned());
    r.tasks()
        .planned(&read.spec, &p, from, read.counters(), now_ms)
        .await
        .unwrap()
}

/// The planner sets the task it `read` to end with `result`.
pub(super) async fn end(
    r: &impl Rig,
    read: &TaskSnapshot,
    result: &TaskResult,
    now_ms: u64,
) -> Weighed {
    match r.tasks().end(read, None, result, now_ms).await.unwrap() {
        Ending::Gone => Weighed::Gone,
        Ending::Refused => Weighed::Refused,
        Ending::Ended { snapshot, .. } => Weighed::Ended(snapshot),
    }
}

/// The task set to end is in Postgres, holding what it was set to end
/// with: the planner stores it.
pub(super) async fn store(r: &impl Rig, task: &TaskSnapshot) {
    r.tasks()
        .stored(&task.spec, Some(task), held(task))
        .await
        .unwrap();
}

/// The task, whatever it holds, is in Postgres and stored.
async fn wipe(r: &impl Rig, spec: &TaskSpec) {
    let task = r.snapshot(spec.id).await;
    let held = decide::failed(spec, Failure::internal("stored"), TaskEnd::Unplanned, 0);
    r.tasks().stored(spec, task.as_ref(), &held).await.unwrap();
}

// ---- the scenarios -----------------------------------------------------

pub(super) async fn the_first_whole_success_wins_cancels_its_racers_and_hands_the_task_back(
    r: &impl Rig,
) {
    let spec = planned(r).await;
    assert_eq!(take(r, light_a()).await.len(), 1);
    assert_eq!(take(r, heavy_a()).await.len(), 1);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent, "planned");

    finished(r, &spec, 1, None, 3_000).await;
    let task = live(r, &spec).await;
    assert_eq!(
        (task.winner, task.ends, task.result.is_none()),
        (Some(1), 1, true),
        "won, and left to the planner to end"
    );
    assert_eq!(r.cancelled(spec.id).await, [0], "the racer");
    assert_eq!(
        state_of(r, &spec, 0).await,
        ItemState::Absent,
        "the racer's item left its pool with the win"
    );
    assert_eq!(task_item(r, &spec).await, ItemState::Open, "handed back");

    // The racer got through too, late: it changes nothing, and hands
    // nothing back.
    finished(r, &spec, 0, None, 3_050).await;
    let task = live(r, &spec).await;
    assert_eq!((task.winner, task.ends), (Some(1), 1));

    // The planner ends it with the winner's result, and stores it.
    let ended = weigh(r, &[], 3_100).await.ended();
    let result = held(&ended);
    assert_eq!(
        (
            result.status(),
            result.scraper().cloned(),
            result.total_ms(),
            result.artifacts().len()
        ),
        (Ended::Success, Some(heavy_a()), 3_100, 1)
    );
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    // A planner's write once the task is set to end writes nothing.
    assert_eq!(write(r, &task, &[last_route()], 3_150).await, Once::Before);
    assert_eq!(state_of(r, &spec, 2).await, ItemState::Absent);
    store(r, &ended).await;
    assert!(r.snapshot(spec.id).await.is_none(), "its live data wiped");
    assert!(r.timetable().await.is_empty(), "its entries left with it");
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
}

pub(super) async fn a_success_short_of_the_result_is_a_failure(r: &impl Rig) {
    let spec = planned(r).await;
    let mut short = report(&spec, 0, None);
    short.artifacts.clear();
    step_finished(r, &short, 2_000).await;
    let f = failures(r, &spec).await;
    assert_eq!(f[&0].reason, FailureReason::Engine, "{:?}", f[&0]);
    assert!(
        f[&0].message.contains("text-a made or not made 0 times"),
        "{}",
        f[&0].message
    );
    assert_eq!(task_item(r, &spec).await, ItemState::Open, "handed back");

    // A success whose page was not judged whole is not one either.
    let mut unjudged = report(&spec, 1, None);
    unjudged.verdict = None;
    step_finished(r, &unjudged, 2_100).await;
    assert_eq!(live(r, &spec).await.winner, None, "neither won");
    assert_eq!(weigh(r, &[last_route()], 2_200).await.planned(), Once::Now);
    assert_eq!(state_of(r, &spec, 2).await, ItemState::Open);

    finished(r, &spec, 2, None, 4_000).await;
    let ended = weigh(r, &[], 4_100).await.ended();
    assert_eq!(held(&ended).status(), Ended::Success);
    store(r, &ended).await;
}

pub(super) async fn a_failed_route_hands_the_task_back_and_the_planner_ends_it(r: &impl Rig) {
    let spec = planned(r).await;
    take(r, light_a()).await;
    take(r, heavy_a()).await;

    finished(r, &spec, 0, blocked(), 2_000).await;
    assert_eq!(
        task_item(r, &spec).await,
        ItemState::Open,
        "handed back to the planners while the other route runs"
    );
    finished(r, &spec, 0, blocked(), 2_050).await;
    finished(r, &spec, 1, blocked(), 2_100).await;
    assert_eq!(live(r, &spec).await.ends, 2, "an end each, a replay none");
    assert!(live(r, &spec).await.result.is_none(), "time is left");

    // The planner hears both and adds a route, set at 50 s: its own time
    // reaches the task's deadline.
    assert_eq!(weigh(r, &[last_route()], 50_000).await.planned(), Once::Now);
    let task = live(r, &spec).await;
    assert_eq!(task.plan.unwrap().heard, [0, 1]);
    assert_eq!(
        task_item(r, &spec).await,
        ItemState::Absent,
        "every end heard: the planner's write took it out"
    );
    assert_eq!(state_of(r, &spec, 2).await, ItemState::Open);
    assert_eq!(leases(r, &spec, 2).await, [lease_end(DEADLINE)]);
    assert_eq!(take(r, heavy_a()).await, [item_id(spec.id, 2)]);

    // It fails too, and nothing its routes showed ends the task: the
    // planner, with no route left, ends it with its own failure.
    finished(r, &spec, 2, fail(FailureReason::Timeout, "slow"), 60_000).await;
    assert_eq!(take_tasks(r).await, 1);
    let read = live(r, &spec).await;
    assert!(decide::ended(&read).is_none());
    let none_left = Failure::new(FailureReason::Blocked, "no route is left");
    let result = decide::failed(&spec, none_left.clone(), TaskEnd::NoRoute, 60_100);
    let ended = end(r, &read, &result, 60_100).await.ended();
    assert_eq!(error(held(&ended)).message, none_left.message);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    store(r, &ended).await;
    assert!(r.snapshot(spec.id).await.is_none());
}

pub(super) async fn the_planners_write_hears_every_end_and_refuses_a_stale_read(r: &impl Rig) {
    let spec = planned(r).await;
    finished(r, &spec, 0, blocked(), 2_000).await;
    // A planner takes the task and reads it.
    assert_eq!(take_tasks(r).await, 1);
    let seen = live(r, &spec).await;
    assert_eq!(
        seen.counters(),
        Counters {
            planned: 1,
            ends: 1
        }
    );

    // Step 1 ends while the planner holds the task: the end is counted,
    // and the task is not set in the task pool twice.
    finished(r, &spec, 1, blocked(), 2_100).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Claimed);

    // The planner's write on what it read: an end came since, so nothing
    // is written and the task is set in the task pool again, for a planner
    // to weigh the end this one did not read.
    assert_eq!(write(r, &seen, &[last_route()], 2_200).await, Once::Before);
    assert_eq!(
        task_item(r, &spec).await,
        ItemState::Open,
        "the end not lost"
    );
    assert_eq!(
        state_of(r, &spec, 2).await,
        ItemState::Absent,
        "no route set"
    );
    // Its write that ends the task is refused the same way.
    assert_eq!(take_tasks(r).await, 1);
    let result = decide::failed(&spec, Failure::internal("stale"), TaskEnd::Unplanned, 2_250);
    assert!(matches!(
        end(r, &seen, &result, 2_250).await,
        Weighed::Refused
    ));
    assert_eq!(task_item(r, &spec).await, ItemState::Open);

    // The next planner reads both ends and adds a route.
    assert_eq!(weigh(r, &[last_route()], 2_300).await.planned(), Once::Now);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    let task = live(r, &spec).await;
    let p = task.plan.clone().unwrap();
    assert_eq!(
        (task.planned, p.steps.len(), p.heard.as_slice()),
        (2, 3, &[0, 1][..])
    );
    assert_eq!(
        p.steps.iter().map(|s| s.offered_at_ms).collect::<Vec<_>>(),
        [1_000, 1_000, 2_300],
        "each route with when it was set"
    );

    // A planner that read the task before that write writes nothing, and
    // leaves the task's item as it is.
    let stale = TaskSnapshot {
        ends: task.ends,
        ..seen
    };
    assert_eq!(write(r, &stale, &[], 2_400).await, Once::Before);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    assert_eq!(live(r, &spec).await.planned, 2);
    assert!(live(r, &spec).await.result.is_none());
}

pub(super) async fn the_win_cancels_a_step_set_after_the_winner_was_claimed(r: &impl Rig) {
    let spec = planned(r).await;
    take(r, light_a()).await;
    // Step 0's claim read the plan with steps 0 and 1 only.
    let start = r.tasks().backend.step_start(spec.id, 0).await.unwrap();
    finished(r, &spec, 1, blocked(), 2_000).await;
    assert_eq!(weigh(r, &[last_route()], 2_100).await.planned(), Once::Now);
    assert_eq!(take(r, heavy_a()).await, [item_id(spec.id, 2)]);

    r.tasks()
        .step_finished(&start, &report(&spec, 0, None), 3_000)
        .await
        .unwrap();
    assert_eq!(live(r, &spec).await.winner, Some(0));
    assert_eq!(
        r.cancelled(spec.id).await,
        [2],
        "the route set after the winner's claim; step 1 had ended"
    );
    assert_eq!(state_of(r, &spec, 2).await, ItemState::Absent);
}

pub(super) async fn the_requests_own_error_ends_the_task_when_the_planner_weighs_it(r: &impl Rig) {
    let spec = planned(r).await;
    take(r, light_a()).await;
    take(r, heavy_a()).await;
    let user = fail(FailureReason::NoSuchPage, "http status 410");
    finished(r, &spec, 0, user, 2_000).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Open, "handed back");
    assert!(live(r, &spec).await.result.is_none(), "the planner ends it");

    let ended = weigh(r, &[], 2_100).await.ended();
    let e = error(held(&ended));
    assert_eq!(e.reason, FailureReason::NoSuchPage);
    assert_eq!(e.message, format!("{}: http status 410", light_a()));
    assert_eq!(r.cancelled(spec.id).await, [1], "the other route stops");
    assert_eq!(state_of(r, &spec, 1).await, ItemState::Absent);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    store(r, &ended).await;
}

pub(super) async fn steps_no_scraper_took_stop_with_the_task_at_its_deadline(r: &impl Rig) {
    let spec = planned(r).await;
    due(r, TaskDue::Deadline { task: spec.id }, DEADLINE).await;
    assert!(live(r, &spec).await.deadline_passed);
    assert_eq!(task_item(r, &spec).await, ItemState::Open, "handed back");

    let ended = weigh(r, &[], DEADLINE).await.ended();
    let e = error(held(&ended));
    assert_eq!(e.reason, FailureReason::Timeout);
    assert_eq!(
        e.waited_on.as_deref(),
        Some(&WaitedOn::Scraper { scraper: light_a() })
    );
    for waiting in [
        format!("step 0 waiting for a scraper of kind {}", light_a()),
        format!("step 1 waiting for a scraper of kind {}", heavy_a()),
    ] {
        assert!(e.message.contains(&waiting), "{}", e.message);
    }
    assert_eq!(r.cancelled(spec.id).await, [0, 1]);
    for step in [0, 1] {
        assert_eq!(
            state_of(r, &spec, step).await,
            ItemState::Absent,
            "step {step}"
        );
    }
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    store(r, &ended).await;
    assert!(r.timetable().await.is_empty());
}

pub(super) async fn a_task_no_planner_took_fails_at_its_deadline(r: &impl Rig) {
    let spec = spec(DEADLINE);
    r.create(&spec).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Open);
    due(r, TaskDue::Deadline { task: spec.id }, DEADLINE).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Open, "there once");
    let ended = weigh(r, &[], DEADLINE).await.ended();
    let e = error(held(&ended));
    assert_eq!(
        (e.reason, e.waited_on.as_deref()),
        (FailureReason::Timeout, Some(&WaitedOn::Planner))
    );
    assert!(e.message.contains("before it was planned"), "{}", e.message);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    store(r, &ended).await;
    assert!(r.snapshot(spec.id).await.is_none());
}

pub(super) async fn a_task_a_dead_planner_held_is_offered_again_at_its_deadline(r: &impl Rig) {
    let spec = spec(DEADLINE);
    r.create(&spec).await;
    // A planner takes it and dies holding it.
    assert_eq!(take_tasks(r).await, 1);
    assert_eq!(task_item(r, &spec).await, ItemState::Claimed);
    due(r, TaskDue::Deadline { task: spec.id }, DEADLINE).await;
    assert_eq!(
        task_item(r, &spec).await,
        ItemState::Open,
        "the dead planner's claim let go"
    );
    let ended = weigh(r, &[], DEADLINE + 10).await.ended();
    assert_eq!(
        error(held(&ended)).waited_on.as_deref(),
        Some(&WaitedOn::Planner)
    );
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
}

pub(super) async fn a_task_at_its_deadline_ends_and_its_running_step_stops(r: &impl Rig) {
    let spec = planned(r).await;
    take(r, light_a()).await;
    finished(r, &spec, 1, blocked(), 2_000).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Open);
    // No planner took it again by its deadline: it ends then, saying what
    // it waited on, and the route still running stops.
    due(r, TaskDue::Deadline { task: spec.id }, DEADLINE).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Open, "there once");
    let ended = weigh(r, &[], DEADLINE).await.ended();
    let e = error(held(&ended));
    assert_eq!(
        (e.reason, e.waited_on.as_deref()),
        (
            FailureReason::Timeout,
            Some(&WaitedOn::Step { scraper: light_a() })
        )
    );
    assert!(
        e.message
            .contains(&format!("step 0 running on {}", light_a())),
        "{}",
        e.message
    );
    assert_eq!(r.cancelled(spec.id).await, [0]);
    assert_eq!(state_of(r, &spec, 0).await, ItemState::Absent);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);

    // The stopped step reports after: it changes nothing.
    finished(
        r,
        &spec,
        0,
        fail(FailureReason::Canceled, "cancelled"),
        DEADLINE + 50,
    )
    .await;
    let task = live(r, &spec).await;
    assert_eq!(held(&task).total_ms(), DEADLINE);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    store(r, &ended).await;
}

pub(super) async fn a_step_whose_scraper_died_fails_at_its_lease_end_and_cannot_win(r: &impl Rig) {
    let spec = planned(r).await;
    take(r, light_a()).await;
    take(r, heavy_a()).await;
    finished(r, &spec, 1, blocked(), 2_000).await;
    assert_eq!(take_tasks(r).await, 1, "handed back; a planner holds it");

    // Step 0's deadline was 6 s; its scraper never reported.
    due(
        r,
        TaskDue::ScrapeLease {
            task: spec.id,
            step: 0,
        },
        lease_end(6_000),
    )
    .await;
    let f = failures(r, &spec).await;
    assert_eq!(f[&0].reason, FailureReason::Lost);
    assert_eq!(
        f[&0].waited_on.as_deref(),
        Some(&WaitedOn::Step { scraper: light_a() })
    );
    assert_eq!(r.cancelled(spec.id).await, [0]);
    assert_eq!(state_of(r, &spec, 0).await, ItemState::Absent);
    let task = live(r, &spec).await;
    assert_eq!(task.ends, 2, "handed back");
    assert_eq!(
        task_item(r, &spec).await,
        ItemState::Claimed,
        "still the planner's, to weigh"
    );

    // Its report comes after all: the step was given up and cannot win.
    finished(r, &spec, 0, None, 8_100).await;
    assert_eq!(live(r, &spec).await.winner, None);
    // A lease end of a step that reported does nothing.
    due(
        r,
        TaskDue::ScrapeLease {
            task: spec.id,
            step: 1,
        },
        lease_end(21_000),
    )
    .await;
    assert_eq!(failures(r, &spec).await[&1].reason, FailureReason::Blocked);
    assert_eq!(live(r, &spec).await.ends, 2);
}

pub(super) async fn a_step_gone_from_its_pool_without_a_report_fails_at_its_lease_end(
    r: &impl Rig,
) {
    let spec = planned(r).await;
    take(r, light_a()).await;
    r.pool()
        .complete(&pool::steps(&light_a()), &item_id(spec.id, 0))
        .await
        .unwrap();
    due(
        r,
        TaskDue::ScrapeLease {
            task: spec.id,
            step: 0,
        },
        lease_end(6_000),
    )
    .await;
    let f = failures(r, &spec).await;
    assert!(
        f[&0].message.contains("left its pool without its report"),
        "{}",
        f[&0].message
    );
    assert_eq!(r.cancelled(spec.id).await, Vec::<StepId>::new());
    assert_eq!(task_item(r, &spec).await, ItemState::Open, "handed back");
}

pub(super) async fn the_sweep_ends_a_task_with_what_it_waited_on(r: &impl Rig) {
    let spec = planned(r).await;
    take(r, light_a()).await;
    let at = 180_000;
    let Abandoned::Ending(ended) = r.tasks().abandon(spec.id, at).await.unwrap() else {
        panic!("set to end")
    };
    let e = error(held(&ended));
    assert_eq!(e.reason, FailureReason::Timeout);
    assert_eq!(
        e.waited_on.as_deref(),
        Some(&WaitedOn::Step { scraper: light_a() })
    );
    assert!(e.message.contains("step 0 running on"), "{}", e.message);
    assert!(
        e.message.contains("step 1 waiting for a scraper"),
        "{}",
        e.message
    );
    assert_eq!(r.cancelled(spec.id).await, [0, 1]);
    for step in [0, 1] {
        assert_eq!(state_of(r, &spec, step).await, ItemState::Absent);
    }
    // Swept again before it is stored: the same end, to store.
    let Abandoned::Ending(again) = r.tasks().abandon(spec.id, at + 1).await.unwrap() else {
        panic!("set to end")
    };
    assert_eq!(held(&again).total_ms(), held(&ended).total_ms());
    store(r, &ended).await;
    assert!(matches!(
        r.tasks().abandon(spec.id, at + 2).await.unwrap(),
        Abandoned::Gone
    ));
}

pub(super) async fn a_task_set_to_end_is_ended_once_and_nothing_after_writes_it(r: &impl Rig) {
    let spec = planned(r).await;
    let read = live(r, &spec).await;
    let result = decide::failed(&spec, Failure::internal("first"), TaskEnd::Unplanned, 3_000);
    let Ending::Ended {
        now: true,
        snapshot,
    } = r.tasks().end(&read, None, &result, 3_000).await.unwrap()
    else {
        panic!("set to end now")
    };
    assert_eq!(
        r.cancelled(spec.id).await,
        [0, 1],
        "the steps it had out stop with it"
    );
    for step in [0, 1] {
        assert_eq!(state_of(r, &spec, step).await, ItemState::Absent);
    }
    assert_eq!(
        stores(r).await,
        [(TaskDue::Store { task: spec.id }, 3_000 + STORE_WITHIN_MS)]
    );
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);

    // Set to end once: another end holds the first result, and nothing a
    // step, a lease, the deadline or a planner does writes it.
    let other = decide::failed(
        &spec,
        Failure::internal("second"),
        TaskEnd::Unplanned,
        3_100,
    );
    let Ending::Ended {
        now: false,
        snapshot: before,
    } = r.tasks().end(&read, None, &other, 3_100).await.unwrap()
    else {
        panic!("set to end before")
    };
    assert_eq!(error(held(&before)).message, "first");
    assert_eq!(write(r, &read, &[last_route()], 3_200).await, Once::Before);
    finished(r, &spec, 1, None, 3_300).await;
    assert_eq!(live(r, &spec).await.winner, None, "no step wins it");
    due(r, TaskDue::Deadline { task: spec.id }, DEADLINE).await;
    due(
        r,
        TaskDue::ScrapeLease {
            task: spec.id,
            step: 0,
        },
        lease_end(6_000),
    )
    .await;
    let task = live(r, &spec).await;
    assert!(task.given_up.is_empty(), "no step given up");
    assert_eq!(error(held(&task)).message, "first");
    assert_eq!(
        task_item(r, &spec).await,
        ItemState::Absent,
        "nothing hands it back"
    );

    store(r, &snapshot).await;
    assert!(r.snapshot(spec.id).await.is_none());
    assert!(r.timetable().await.is_empty());
    // A planner that read it live stores it again: nothing.
    store(r, &snapshot).await;
    assert!(r.snapshot(spec.id).await.is_none());
}

/// The write that stores a task adds its entry to the remote sync's
/// timetable, due as it finished: at once. A store that finds it stored
/// adds nothing.
pub(super) async fn storing_a_task_sets_its_files_to_sync_at_once(r: &impl Rig) {
    let spec = planned(r).await;
    let read = live(r, &spec).await;
    let result = decide::failed(&spec, Failure::internal("ended"), TaskEnd::Unplanned, 3_000);
    let task = end(r, &read, &result, 3_000).await.ended();
    assert!(
        r.sync().await.is_empty(),
        "nothing moves before it is stored"
    );

    store(r, &task).await;
    let sync = SyncDue { task: spec.id };
    let due = r.sync().await;
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].0, sync);
    assert!(
        due[0].1 <= r.tasks().clock().now_ms(),
        "due as it was stored: at once"
    );
    store(r, &task).await;
    assert_eq!(r.sync().await, due, "added once");
}

pub(super) async fn a_task_set_to_end_not_stored_is_offered_again_when_its_store_is_due(
    r: &impl Rig,
) {
    let spec = planned(r).await;
    finished(r, &spec, 1, None, 3_000).await;
    // The planner sets it to end and dies before it stores it.
    let ended = weigh(r, &[], 3_100).await.ended();
    let store_due = TaskDue::Store { task: spec.id };
    let due_at = 3_100 + STORE_WITHIN_MS;
    assert_eq!(stores(r).await, [(store_due.clone(), due_at)]);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);

    // Its store is due: it is handed back, and its store set as far on.
    due(r, store_due.clone(), due_at).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Open);
    assert_eq!(
        stores(r).await,
        [(store_due.clone(), due_at + STORE_WITHIN_MS)]
    );
    // A planner takes it and dies too: when its store is due again, its
    // claim is let go.
    assert_eq!(take_tasks(r).await, 1);
    due(r, store_due.clone(), due_at + STORE_WITHIN_MS).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Open);

    // The next planner stores it with the result it was set to end with.
    let again = weigh(r, &[], due_at * 2).await.ended();
    assert_eq!(
        (held(&again).status(), held(&again).total_ms()),
        (Ended::Success, held(&ended).total_ms())
    );
    store(r, &again).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    assert!(r.timetable().await.is_empty());
    // A store due after it was stored does nothing.
    due(r, store_due, due_at * 3).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    assert!(r.timetable().await.is_empty());
}

pub(super) async fn a_task_that_is_gone_is_never_written(r: &impl Rig) {
    let spec = planned(r).await;
    let seen = live(r, &spec).await;
    wipe(r, &spec).await;
    assert!(r.timetable().await.is_empty(), "its entries left with it");
    finished(r, &spec, 1, None, 3_000).await;
    finished(r, &spec, 0, blocked(), 3_000).await;
    assert_eq!(write(r, &seen, &[last_route()], 3_000).await, Once::Gone);
    assert_eq!(state_of(r, &spec, 2).await, ItemState::Absent);
    let result = decide::failed(&spec, Failure::internal("late"), TaskEnd::Unplanned, 3_000);
    assert!(matches!(end(r, &seen, &result, 3_000).await, Weighed::Gone));
    assert!(!r.tasks().late(spec.id, 0, 3_000).await.unwrap());
    due(r, TaskDue::Deadline { task: spec.id }, DEADLINE).await;
    due(r, TaskDue::Store { task: spec.id }, DEADLINE).await;
    due(
        r,
        TaskDue::ScrapeLease {
            task: spec.id,
            step: 0,
        },
        DEADLINE,
    )
    .await;
    assert!(r.snapshot(spec.id).await.is_none());
    assert!(r.tasks().backend.task(spec.id).await.unwrap().is_none());
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    assert!(r.timetable().await.is_empty());
}

pub(super) async fn the_timetable_holds_the_deadline_and_each_set_steps_lease_end(r: &impl Rig) {
    let spec = spec(DEADLINE);
    r.create(&spec).await;
    assert_eq!(
        r.timetable().await,
        [(TaskDue::Deadline { task: spec.id }, DEADLINE)]
    );
    r.tasks()
        .planned(&spec, &first_routes(), 0, Counters::default(), 1_000)
        .await
        .unwrap();
    let lease = |step| TaskDue::ScrapeLease {
        task: spec.id,
        step,
    };
    assert_eq!(
        r.timetable().await,
        [
            (lease(0), lease_end(6_000)),
            (lease(1), lease_end(21_000)),
            (TaskDue::Deadline { task: spec.id }, DEADLINE),
        ]
    );
    // A route added later has its lease from when it was set.
    let seen = live(r, &spec).await;
    assert_eq!(write(r, &seen, &[last_route()], 2_000).await, Once::Now);
    assert_eq!(
        r.timetable().await,
        [
            (lease(0), lease_end(6_000)),
            (lease(1), lease_end(21_000)),
            (lease(2), lease_end(62_000)),
            (TaskDue::Deadline { task: spec.id }, DEADLINE),
        ]
    );
}

pub(super) async fn a_planning_failure_ends_the_task(r: &impl Rig) {
    let spec = spec(DEADLINE);
    r.create(&spec).await;
    assert_eq!(take_tasks(r).await, 1);
    let read = live(r, &spec).await;
    let unservable = Failure::new(FailureReason::Blocked, "no scraper serves it");
    let result = decide::failed(&spec, unservable.clone(), TaskEnd::NoRoute, 500);
    let ended = end(r, &read, &result, 500).await.ended();
    assert_eq!(error(held(&ended)).message, unservable.message);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    store(r, &ended).await;
    assert!(r.snapshot(spec.id).await.is_none());
}

pub(super) async fn a_late_step_hands_its_task_back_once(r: &impl Rig) {
    let spec = planned(r).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    let late = |step: StepId, now_ms: u64| r.tasks().late(spec.id, step, now_ms);
    assert!(late(0, 2_000).await.unwrap());
    assert_eq!(task_item(r, &spec).await, ItemState::Open, "handed back");
    let task = live(r, &spec).await;
    assert_eq!((task.late, task.ends), (Some(0), 1));
    assert!(!late(0, 2_100).await.unwrap(), "told once");
    assert!(!late(1, 2_100).await.unwrap(), "one step a task");

    // The planner weighs it and adds a route beside it: the write takes
    // the task out of the pool, and it stays out.
    assert_eq!(weigh(r, &[last_route()], 2_200).await.planned(), Once::Now);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
    assert_eq!(live(r, &spec).await.plan.unwrap().late, Some(0));
    assert!(!late(1, 2_400).await.unwrap());
    assert!(!late(2, 2_400).await.unwrap());
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);
}

pub(super) async fn a_step_that_settled_is_never_late_nor_one_of_a_task_won_or_set_to_end(
    r: &impl Rig,
) {
    let spec = planned(r).await;
    let late = |step: StepId, now_ms: u64| r.tasks().late(spec.id, step, now_ms);
    finished(r, &spec, 1, blocked(), 2_000).await;
    assert!(!late(1, 2_100).await.unwrap(), "its record came");
    assert_eq!(weigh(r, &[last_route()], 2_200).await.planned(), Once::Now);
    finished(r, &spec, 0, None, 2_300).await;
    assert_eq!(live(r, &spec).await.winner, Some(0));
    assert!(!late(2, 2_400).await.unwrap(), "the win cancelled it");
    let ended = weigh(r, &[], 2_500).await.ended();
    assert!(!late(2, 2_550).await.unwrap(), "the task is set to end");
    assert_eq!(live(r, &spec).await.late, None);
    store(r, &ended).await;
    assert!(!late(2, 2_600).await.unwrap(), "the task is gone");
}

// ---- the parses --------------------------------------------------------

/// The task of the parse scenarios: two formats, each made by a parser of
/// the document its step stores.
pub(super) fn spec_to_parse() -> TaskSpec {
    TaskSpec {
        formats: vec![TEXT_A.format, TEXT_B.format],
        ..spec(DEADLINE)
    }
}

/// `first_routes()` with each step handing its document to two parsers,
/// `parser-a` (making text-a) and `parser-b` (text-b).
pub(super) fn routes_to_parse() -> Plan {
    let mut p = first_routes();
    let share = |parser: &str, format: crate::model::Format| Conversion {
        parser: parser.into(),
        content: PAGE,
        formats: vec![format],
    };
    for step in &mut p.steps {
        step.work = Assignment {
            own: Vec::new(),
            conversions: vec![
                share("parser-a", TEXT_A.format),
                share("parser-b", TEXT_B.format),
            ],
        };
    }
    p
}

/// A task to parse, created and planned at 1 s.
async fn planned_to_parse(r: &impl Rig) -> TaskSpec {
    let spec = spec_to_parse();
    r.create(&spec).await;
    assert_eq!(
        r.tasks()
            .planned(&spec, &routes_to_parse(), 0, Counters::default(), 1_000)
            .await
            .unwrap(),
        Once::Now
    );
    spec
}

/// Step `step`'s whole report on a task to parse: no artifact of its own,
/// its document stored for the parsers.
pub(super) fn with_document(spec: &TaskSpec, step: StepId) -> StepRecord {
    let mut o = report(spec, step, None);
    o.artifacts.clear();
    o.document = Some(StoredDocument {
        content: PAGE,
        storage_key: document_key(spec, step),
        size: 100,
        charset: Some("utf-8".into()),
        snapshots: Vec::new(),
    });
    o
}

fn document_key(spec: &TaskSpec, step: StepId) -> String {
    format!("d/20260101/{}/{step}/doc-a.html", spec.id)
}

/// The parses parsers of type `parser` take now, each read with its task.
pub(super) async fn take_parses(r: &impl Rig, parser: &str) -> Vec<PickedParse> {
    r.tasks()
        .backend
        .claim_parses(&pool::parses(parser), parser, 10, 0)
        .await
        .unwrap()
        .into_iter()
        .map(|claimed| match claimed.work {
            Work::Read(parse) => parse,
            _ => panic!("the parse reads"),
        })
        .collect()
}

async fn parse_state(r: &impl Rig, spec: &TaskSpec, parser: &str) -> ItemState {
    r.pool()
        .states(&pool::parses(parser), &[item_id(spec.id, 1)])
        .await
        .unwrap()[0]
}

/// The parse leases in the timetable: each parser with when its lease
/// ends.
async fn parse_leases(r: &impl Rig) -> Vec<(String, u64)> {
    let mut leases: Vec<(String, u64)> = r
        .timetable()
        .await
        .into_iter()
        .filter_map(|(d, at)| match d {
            TaskDue::ParseLease { parser, .. } => Some((parser, at)),
            _ => None,
        })
        .collect();
    leases.sort();
    leases
}

/// A parse's record: every format asked of it made, unless `failure`.
fn parse_record(parse: &ParseSpec, failure: Option<Failure>) -> ParseRecord {
    let artifacts = if failure.is_none() {
        parse
            .formats
            .iter()
            .map(|format| Artifact {
                format: format.clone(),
                storage_key: format!("a/20260101/{}/{}/{format}", parse.task_id, parse.parser),
                size: 10,
                content_type: "text/plain".into(),
            })
            .collect()
    } else {
        Vec::new()
    };
    ParseRecord {
        step_id: parse.step_id,
        parser: parse.parser.clone(),
        instance: Some(format!("{}-1", parse.parser)),
        artifacts,
        duration_ms: Some(40),
        failure,
    }
}

pub(super) async fn parse_finished(
    r: &impl Rig,
    parse: &ParseSpec,
    failure: Option<Failure>,
    now_ms: u64,
) {
    r.tasks()
        .parse_finished(parse, &parse_record(parse, failure), now_ms)
        .await
        .unwrap();
}

/// What the task's parses recorded: each parser with its failure's
/// message (none when it made its formats); none for a parse not
/// recorded.
async fn recorded(r: &impl Rig, spec: &TaskSpec) -> Vec<(String, Option<Option<String>>)> {
    live(r, spec)
        .await
        .parses
        .iter()
        .map(|p| {
            let record = p.record.as_ref();
            (
                p.spec.parser.clone(),
                record.map(|r| r.failure.as_ref().map(|f| f.message.clone())),
            )
        })
        .collect()
}

pub(super) async fn a_win_sets_its_parses_and_the_task_ends_once_each_recorded(r: &impl Rig) {
    let spec = planned_to_parse(r).await;
    take(r, light_a()).await;
    take(r, heavy_a()).await;
    step_finished(r, &with_document(&spec, 1), 3_000).await;
    let task = live(r, &spec).await;
    assert_eq!(task.winner, Some(1));
    assert_eq!(
        recorded(r, &spec).await,
        [
            ("parser-a".to_string(), None),
            ("parser-b".to_string(), None)
        ],
        "a parse for each parser's share of its document"
    );
    assert_eq!(r.cancelled(spec.id).await, [0]);
    assert_eq!(
        parse_leases(r).await,
        [
            ("parser-a".to_string(), lease_end(DEADLINE)),
            ("parser-b".to_string(), lease_end(DEADLINE)),
        ]
    );

    // The planner weighs the win: its parses are not recorded, so it waits.
    assert_eq!(weigh(r, &[], 3_100).await.planned(), Once::Now);
    assert_eq!(task_item(r, &spec).await, ItemState::Absent);

    // Each parser takes its parse, read from the task.
    let a = take_parses(r, "parser-a").await;
    assert_eq!(a.len(), 1);
    assert_eq!(
        (a[0].spec.storage_key.clone(), a[0].spec.formats.clone()),
        (document_key(&spec, 1), vec![TEXT_A.format])
    );
    assert!(!a[0].canceled);
    let b = take_parses(r, "parser-b").await;
    assert_eq!(b.len(), 1);
    assert_eq!(parse_state(r, &spec, "parser-b").await, ItemState::Claimed);

    parse_finished(r, &a[0].spec, None, 3_500).await;
    assert_eq!(task_item(r, &spec).await, ItemState::Open, "handed back");
    assert_eq!(parse_state(r, &spec, "parser-a").await, ItemState::Absent);
    parse_finished(r, &a[0].spec, None, 3_550).await;
    assert_eq!(live(r, &spec).await.ends, 2, "a replay hands nothing back");
    assert_eq!(
        weigh(r, &[], 3_600).await.planned(),
        Once::Now,
        "still parsing"
    );

    parse_finished(r, &b[0].spec, None, 4_000).await;
    assert!(
        parse_leases(r).await.is_empty(),
        "each record took its lease out"
    );
    let ended = weigh(r, &[], 4_100).await.ended();
    let result = held(&ended);
    assert_eq!(
        (
            result.status(),
            result.scraper().cloned(),
            result.total_ms()
        ),
        (Ended::Success, Some(heavy_a()), 4_100)
    );
    assert_eq!(
        result
            .artifacts()
            .iter()
            .map(|a| a.format.clone())
            .collect::<Vec<_>>(),
        [TEXT_A.format, TEXT_B.format],
        "the parses' artifacts, in the request's order"
    );
    store(r, &ended).await;
    assert!(r.snapshot(spec.id).await.is_none());
    assert!(r.timetable().await.is_empty());
}

pub(super) async fn a_failed_parse_fails_the_task_with_it(r: &impl Rig) {
    let spec = planned_to_parse(r).await;
    step_finished(r, &with_document(&spec, 1), 2_000).await;
    let a = take_parses(r, "parser-a").await;
    let b = take_parses(r, "parser-b").await;
    // Parser b reports success short of its format: it is kept failed.
    let mut short = parse_record(&b[0].spec, None);
    short.artifacts.clear();
    r.tasks()
        .parse_finished(&b[0].spec, &short, 2_500)
        .await
        .unwrap();
    parse_finished(
        r,
        &a[0].spec,
        fail(FailureReason::Parser, "the document is no page"),
        2_600,
    )
    .await;
    assert_eq!(
        recorded(r, &spec).await,
        [
            (
                "parser-a".to_string(),
                Some(Some("the document is no page".to_string()))
            ),
            (
                "parser-b".to_string(),
                Some(Some(
                    "parser parser-b reported success with no text-b artifact".to_string()
                ))
            ),
        ]
    );
    let ended = weigh(r, &[], 3_000).await.ended();
    let e = error(held(&ended));
    assert_eq!(
        (e.reason, e.message.as_str()),
        (
            FailureReason::Parser,
            "parser parser-a: the document is no page"
        ),
        "the first parse that failed"
    );
    store(r, &ended).await;
}

pub(super) async fn a_parse_no_parser_finished_is_given_up_at_its_lease_end(r: &impl Rig) {
    let spec = planned_to_parse(r).await;
    step_finished(r, &with_document(&spec, 1), 3_000).await;
    assert_eq!(weigh(r, &[], 3_100).await.planned(), Once::Now);
    // Parser b takes its parse and stops; no parser of type a takes its.
    assert_eq!(take_parses(r, "parser-b").await.len(), 1);

    let lease = |parser: &str| TaskDue::ParseLease {
        task: spec.id,
        step: 1,
        parser: parser.into(),
    };
    due(r, lease("parser-a"), lease_end(DEADLINE)).await;
    let task = live(r, &spec).await;
    let given_up = task.parses[0].record.as_ref().expect("given up");
    let f = given_up.failure.as_ref().expect("failed");
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (
            FailureReason::NotTaken,
            Some(&WaitedOn::Parser {
                parser: "parser-a".into()
            })
        )
    );
    assert!(
        f.message
            .contains("was not taken by a parser of type parser-a"),
        "{}",
        f.message
    );
    assert_eq!(parse_state(r, &spec, "parser-a").await, ItemState::Absent);
    assert_eq!(task_item(r, &spec).await, ItemState::Open, "handed back");
    assert_eq!(r.cancelled(spec.id).await, [0], "no parser held it");

    due(r, lease("parser-b"), lease_end(DEADLINE)).await;
    let task = live(r, &spec).await;
    let f = task.parses[1]
        .record
        .as_ref()
        .unwrap()
        .failure
        .clone()
        .unwrap();
    assert_eq!(f.reason, FailureReason::Lost);
    assert!(
        f.message.contains("its parser did not report"),
        "{}",
        f.message
    );
    assert_eq!(parse_state(r, &spec, "parser-b").await, ItemState::Absent);
    assert_eq!(
        r.cancelled(spec.id).await,
        [0, 1],
        "its parser told to stop"
    );
    // A lease end of a parse that has its record does nothing.
    due(r, lease("parser-a"), lease_end(DEADLINE) + 1).await;
    assert_eq!(live(r, &spec).await.ends, task.ends);

    let ended = weigh(r, &[], lease_end(DEADLINE) + 2).await.ended();
    assert!(
        error(held(&ended))
            .message
            .starts_with("parser parser-a: the parse of step 1 was not taken"),
        "{}",
        error(held(&ended)).message
    );
}

pub(super) async fn the_tasks_end_cancels_the_parses_it_still_has_out(r: &impl Rig) {
    let spec = planned_to_parse(r).await;
    step_finished(r, &with_document(&spec, 1), 3_000).await;
    assert_eq!(weigh(r, &[], 3_100).await.planned(), Once::Now);
    // Parser a runs its parse; parser b's waits.
    assert_eq!(take_parses(r, "parser-a").await.len(), 1);

    due(r, TaskDue::Deadline { task: spec.id }, DEADLINE).await;
    let ended = weigh(r, &[], DEADLINE).await.ended();
    let e = error(held(&ended));
    assert_eq!(
        (e.reason, e.waited_on.as_deref()),
        (
            FailureReason::Timeout,
            Some(&WaitedOn::Parser {
                parser: "parser-a".into()
            })
        )
    );
    for pending in [
        "the parse of step 1 running on parser parser-a",
        "the parse of step 1 waiting for a parser of type parser-b",
    ] {
        assert!(e.message.contains(pending), "{}", e.message);
    }
    for parser in ["parser-a", "parser-b"] {
        assert_eq!(parse_state(r, &spec, parser).await, ItemState::Absent);
    }
    assert!(parse_leases(r).await.is_empty());
    assert_eq!(
        r.cancelled(spec.id).await,
        [0, 1],
        "the parses, by their step"
    );
    assert_eq!(
        recorded(r, &spec).await,
        [
            ("parser-a".to_string(), None),
            ("parser-b".to_string(), None)
        ],
        "cancelled, not given up"
    );
    store(r, &ended).await;
    assert!(r.timetable().await.is_empty());
}

// ---- the steps running through each seed ------------------------------

/// The isp seed `id`, as a planned step carries it.
fn seed(id: &str) -> ProxyRef {
    ProxyRef {
        id: id.into(),
        kind: ProxyKind::Isp,
        url: Some(format!("http://{id}.invalid:1")),
        market: None,
        sticky_ms: None,
        place: None,
        group: None,
        exit_ip: None,
    }
}

/// `plan()` with steps 0 and 1 out through seed `a`, step 2 through `b`.
fn through_seeds() -> Plan {
    let mut p = plan();
    p.steps[0].proxy = Some(seed("a"));
    p.steps[1].proxy = Some(seed("a"));
    p.steps[2].proxy = Some(seed("b"));
    p
}

/// A task created and planned at 1 s with the first routes of
/// `through_seeds`: steps 0 and 1 out through seed `a`.
async fn planned_through_seeds(r: &impl Rig) -> TaskSpec {
    let spec = spec(DEADLINE);
    r.create(&spec).await;
    let mut first = through_seeds();
    first.steps.truncate(2);
    assert_eq!(
        r.tasks()
            .planned(&spec, &first, 0, Counters::default(), 1_000)
            .await
            .unwrap(),
        Once::Now
    );
    spec
}

pub(super) async fn a_step_runs_through_its_seed_from_its_set_until_it_ends(r: &impl Rig) {
    let spec = planned_through_seeds(r).await;
    assert_eq!(r.running("a", 1_000).await, 2, "both set through it");
    assert_eq!(r.running("b", 1_000).await, 0);
    take(r, light_a()).await;
    take(r, heavy_a()).await;
    finished(r, &spec, 0, blocked(), 2_000).await;
    assert_eq!(r.running("a", 2_000).await, 1, "its failure ended step 0");
    let b = through_seeds().steps[2].clone();
    assert_eq!(weigh(r, &[b], 3_000).await.planned(), Once::Now);
    assert_eq!(r.running("b", 3_000).await, 1, "step 2 set through b");
    take(r, heavy_a()).await;
    finished(r, &spec, 2, None, 4_000).await;
    assert_eq!(live(r, &spec).await.winner, Some(2));
    assert_eq!(r.running("b", 4_000).await, 0, "the winner ended");
    assert_eq!(
        r.running("a", 4_000).await,
        0,
        "the step the win cancelled ended"
    );
    // A report that comes after all counts nothing again.
    finished(r, &spec, 1, None, 4_100).await;
    assert_eq!(r.running("a", 4_100).await, 0);
}

pub(super) async fn the_tasks_end_stops_its_steps_running_through_their_seeds(r: &impl Rig) {
    let spec = planned_through_seeds(r).await;
    take(r, light_a()).await;
    take(r, heavy_a()).await;
    let user = fail(FailureReason::NoSuchPage, "http status 410");
    finished(r, &spec, 0, user, 2_000).await;
    assert_eq!(r.running("a", 2_000).await, 1, "step 1 runs on");
    let ended = weigh(r, &[], 2_100).await.ended();
    assert_eq!(held(&ended).status(), Ended::Failed, "the request's error");
    assert_eq!(r.cancelled(spec.id).await, [1]);
    assert_eq!(r.running("a", 2_100).await, 0, "the end cancelled step 1");
}

pub(super) async fn a_step_nothing_ends_runs_through_its_seed_until_its_lease_end(r: &impl Rig) {
    let spec = planned_through_seeds(r).await;
    take(r, light_a()).await;
    take(r, heavy_a()).await;
    // Their scrapers died: no report comes. Step 0's deadline was 6 s,
    // step 1's 21 s.
    assert_eq!(leases(r, &spec, 0).await, [lease_end(6_000)]);
    assert_eq!(leases(r, &spec, 1).await, [lease_end(21_000)]);
    assert_eq!(r.running("a", lease_end(6_000) - 1).await, 2);
    assert_eq!(
        r.running("a", lease_end(6_000)).await,
        1,
        "step 0's lease ended, given up or not"
    );
    due(
        r,
        TaskDue::ScrapeLease {
            task: spec.id,
            step: 0,
        },
        lease_end(6_000),
    )
    .await;
    assert_eq!(r.running("a", lease_end(6_000)).await, 1);
    assert_eq!(r.running("a", lease_end(21_000) - 1).await, 1);
    assert_eq!(r.running("a", lease_end(21_000)).await, 0);
}

pub(super) async fn a_background_step_runs_through_its_seed_until_it_reports_or_leaves(
    r: &impl Rig,
) {
    let job = |id: u128, proxy: Option<ProxyRef>| ScrapeJob {
        task_id: uuid::Uuid::from_u128(id),
        step_id: 0,
        delivers: crate::model::Delivers::Session,
        loads: crate::model::Loads::Least,
        url: "https://a.example/p".into(),
        site: plan().site,
        country: "US".into(),
        proxy,
        route: crate::model::Route::New,
        capture_session: true,
        session_keep_ms: None,
        actions: Vec::new(),
        site_actions: None,
        may_ask_outside: false,
        deadline_at_ms: 10_000,
        traffic_left_bytes: TRAFFIC_LIMIT_BYTES,
    };
    let offer = |job: ScrapeJob| async move {
        assert!(
            r.tasks()
                .offer_background(&light_a(), &job, 1_000)
                .await
                .unwrap()
        );
    };
    // Reported.
    offer(job(91, Some(seed("a")))).await;
    offer(job(92, None)).await;
    assert_eq!(
        r.running("a", 1_000).await,
        1,
        "the step out directly counts nowhere"
    );
    let spec = spec(DEADLINE);
    let mut o = report(&spec, 0, None);
    o.task_id = uuid::Uuid::from_u128(91);
    let background = crate::tasks::StepStart {
        background: true,
        ..crate::tasks::StepStart::default()
    };
    r.tasks()
        .step_finished(&background, &o, 2_000)
        .await
        .unwrap();
    assert_eq!(r.running("a", 2_000).await, 0, "its report ended it");
    // Taken out (lost with its scraper).
    offer(job(93, Some(seed("a")))).await;
    assert_eq!(r.running("a", 2_000).await, 1);
    r.tasks()
        .remove_background(&light_a(), uuid::Uuid::from_u128(93))
        .await
        .unwrap();
    assert_eq!(r.running("a", 2_000).await, 0, "its removal ended it");
    // Neither: until its lease end.
    offer(job(94, Some(seed("a")))).await;
    assert_eq!(r.running("a", lease_end(10_000) - 1).await, 1);
    assert_eq!(r.running("a", lease_end(10_000)).await, 0);
}

// ---- crawls and maps ---------------------------------------------------

/// A crawl of [`spec`]'s page, a parent.
fn crawl() -> TaskSpec {
    TaskSpec {
        id: TaskId::from_u128(70),
        type_spec: TaskTypeSpec::Crawl(CrawlSpec {
            limit: 10,
            max_depth: 2,
            include: Vec::new(),
            exclude: Vec::new(),
            reach: Reach {
                under: None,
                include_subdomains: false,
                sitemap: SitemapUse::Include,
            },
            ignore_robots: false,
        }),
        ..spec(DEADLINE)
    }
}

/// Page `n` of `parent`: a scrape, its child.
fn child(parent: &TaskSpec, n: u128) -> TaskSpec {
    TaskSpec {
        id: TaskId::from_u128(n),
        parent: Some(parent.id),
        url: format!("https://a.example/{n}"),
        original_url: format!("https://a.example/{n}"),
        ..spec(DEADLINE)
    }
}

/// The parent's turn on what the planner `read` of it, at `now_ms`: the
/// parent's state `state`, `children` made.
async fn turn(
    r: &impl Rig,
    read: &TaskSnapshot,
    state: &str,
    children: &[TaskSpec],
    now_ms: u64,
) -> Once {
    paced_turn(r, read, state, children, now_ms, None).await
}

/// [`turn`], a crawl's next child its pace held back due at
/// `pace_due_at_ms`.
async fn paced_turn(
    r: &impl Rig,
    read: &TaskSnapshot,
    state: &str,
    children: &[TaskSpec],
    now_ms: u64,
    pace_due_at_ms: Option<u64>,
) -> Once {
    let plan = Plan {
        steps: Vec::new(),
        ..plan()
    };
    let turn = Turn {
        plan: &plan,
        state,
        read: read.counters(),
        at_ms: now_ms,
        children,
        pace_due_at_ms,
    };
    r.tasks().turn(read.spec.id, &turn).await.unwrap()
}

/// The entries of the crawl's pace in the timetable.
async fn paces(r: &impl Rig) -> Vec<(TaskDue, u64)> {
    r.timetable()
        .await
        .into_iter()
        .filter(|(d, _)| matches!(d, TaskDue::Pace { .. }))
        .collect()
}

/// A crawl created, then given its first turn at 1 s, which made pages 71
/// and 72.
async fn crawling(r: &impl Rig) -> (TaskSpec, [TaskSpec; 2]) {
    let parent = crawl();
    r.create(&parent).await;
    let children = [child(&parent, 71), child(&parent, 72)];
    let read = live(r, &parent).await;
    assert_eq!(
        turn(r, &read, r#"{"turn":1}"#, &children, 1_000).await,
        Once::Now
    );
    (parent, children)
}

/// The child `spec` planned at `now_ms`: its first routes set.
async fn plan_child(r: &impl Rig, spec: &TaskSpec, now_ms: u64) {
    let read = live(r, spec).await;
    assert_eq!(
        r.tasks()
            .planned(spec, &first_routes(), 0, read.counters(), now_ms)
            .await
            .unwrap(),
        Once::Now
    );
}

pub(super) async fn a_turn_makes_its_children_live_as_tasks_are_made(r: &impl Rig) {
    let (parent, children) = crawling(r).await;
    let task = live(r, &parent).await;
    assert_eq!(
        (task.status, task.planned, task.parent_state.as_deref()),
        (Some(LiveState::Running), 1, Some(r#"{"turn":1}"#))
    );
    assert_eq!(task_item(r, &parent).await, ItemState::Absent, "planned");
    let deadlines: Vec<(TaskDue, u64)> = r
        .timetable()
        .await
        .into_iter()
        .filter(|(d, _)| matches!(d, TaskDue::Deadline { .. }))
        .collect();
    assert_eq!(
        deadlines.len(),
        3,
        "the parent's and each child's: {deadlines:?}"
    );
    for c in &children {
        let made = live(r, c).await;
        assert_eq!(
            (made.status, made.spec.parent),
            (Some(LiveState::Todo), Some(parent.id))
        );
        assert_eq!(task_item(r, c).await, ItemState::Open, "for the planners");
        assert!(deadlines.contains(&(TaskDue::Deadline { task: c.id }, DEADLINE)));
    }
}

pub(super) async fn a_childs_end_reaches_its_parent_and_its_next_turn_hears_it(r: &impl Rig) {
    let (parent, [first, second]) = crawling(r).await;
    let before = live(r, &parent).await;

    // Page 71's route is refused, having spent 300 bytes, and the planner
    // fails it.
    plan_child(r, &first, 1_500).await;
    let mut refused = report(&first, 0, blocked());
    refused.traffic_bytes = 300;
    step_finished(r, &refused, 2_000).await;
    let read = live(r, &first).await;
    let failure = Failure::new(FailureReason::Blocked, "blocked");
    let result = decide::failed(&first, failure, TaskEnd::Unplanned, 2_100);
    store(r, &end(r, &read, &result, 2_100).await.ended()).await;
    assert!(r.snapshot(first.id).await.is_none(), "stored and wiped");

    // Its end is in its parent, which is handed back.
    let task = live(r, &parent).await;
    assert_eq!(task.ends, before.ends + 1);
    assert_eq!(task_item(r, &parent).await, ItemState::Open, "handed back");
    assert_eq!(
        task.traffic_bytes, 300,
        "the child's traffic is its parent's"
    );
    assert_eq!(
        task.child_ends,
        [ChildEnd {
            task_id: first.id,
            url: first.url.clone(),
            replied_url: None,
            status: Ended::Failed,
            artifacts: Vec::new(),
            error: result.failure().map(|(f, _)| f.clone()),
            traffic_bytes: 300,
        }]
    );

    // A turn on what the planner read before is refused, the parent left
    // in the task pool; one on what it reads now hears the end.
    assert_eq!(
        turn(r, &before, r#"{"turn":2}"#, &[], 2_200).await,
        Once::Before
    );
    assert_eq!(task_item(r, &parent).await, ItemState::Open);
    let read = live(r, &parent).await;
    assert_eq!(
        read.parent_state.as_deref(),
        Some(r#"{"turn":1}"#),
        "nothing written"
    );
    assert_eq!(turn(r, &read, r#"{"turn":2}"#, &[], 2_300).await, Once::Now);
    let task = live(r, &parent).await;
    assert!(task.child_ends.is_empty(), "heard");
    assert_eq!(
        (task.parent_state.as_deref(), task.planned),
        (Some(r#"{"turn":2}"#), 2)
    );
    assert_eq!(task_item(r, &parent).await, ItemState::Absent);

    // Page 72 succeeds: its end says where it replied, with what.
    plan_child(r, &second, 2_400).await;
    finished(r, &second, 0, None, 2_500).await;
    let read = live(r, &second).await;
    let Some(Won::Done(result)) = decide::won(&read, 2_600) else {
        panic!("won")
    };
    store(r, &end(r, &read, &result, 2_600).await.ended()).await;
    let task = live(r, &parent).await;
    assert_eq!(task.child_ends.len(), 1, "only what came since the turn");
    let heard = &task.child_ends[0];
    assert_eq!(
        (heard.task_id, heard.status, heard.replied_url.as_deref()),
        (second.id, Ended::Success, Some(second.url.as_str()))
    );
    assert_eq!(heard.artifacts, result.artifacts());
}

/// The result a crawl closed with: what it got, here no page.
fn closed(parent: &TaskSpec, now_ms: u64) -> TaskResult {
    TaskResult::Success {
        task_id: parent.id,
        total_ms: now_ms.saturating_sub(parent.created_at_ms),
        artifacts: Vec::new(),
        scraper: None,
        pages: Vec::new(),
        not_made: Vec::new(),
    }
}

pub(super) async fn a_parents_end_leaves_its_children_still_open_running_on(r: &impl Rig) {
    let parent = crawl();
    r.create(&parent).await;
    // Pages 71 and 72, each given a scrape's time of its own, which outlasts
    // the crawl's.
    let page = |n| TaskSpec {
        deadline_at_ms: DEADLINE + 30_000,
        ..child(&parent, n)
    };
    let (first, second) = (page(71), page(72));
    let read = live(r, &parent).await;
    let made = [first.clone(), second.clone()];
    assert_eq!(
        turn(r, &read, r#"{"turn":1}"#, &made, 1_000).await,
        Once::Now
    );
    // Page 71 is planned and its light route taken when the crawl's
    // deadline falls due; page 72 waits for a planner.
    plan_child(r, &first, 1_500).await;
    assert_eq!(take(r, light_a()).await, [item_id(first.id, 0)]);
    due(r, TaskDue::Deadline { task: parent.id }, DEADLINE).await;
    let read = live(r, &parent).await;
    assert!(read.deadline_passed);
    store(
        r,
        &end(r, &read, &closed(&parent, DEADLINE), DEADLINE)
            .await
            .ended(),
    )
    .await;
    assert!(r.snapshot(parent.id).await.is_none(), "stored and wiped");

    // Its children are left as they were: neither set to end nor stopped,
    // each a scrape like any other.
    for c in [&first, &second] {
        let open = live(r, c).await;
        assert!(open.result.is_none() && !open.deadline_passed, "{}", c.id);
        assert!(
            r.cancelled(c.id).await.is_empty(),
            "{}: no step stopped",
            c.id
        );
    }
    assert_eq!(
        state_of(r, &first, 0).await,
        ItemState::Claimed,
        "its route runs on"
    );
    assert_eq!(state_of(r, &first, 1).await, ItemState::Open);
    assert_eq!(
        task_item(r, &second).await,
        ItemState::Open,
        "for the planners"
    );

    // Page 72 is planned after its crawl ended, as any scrape is.
    plan_child(r, &second, DEADLINE + 100).await;
    assert_eq!(state_of(r, &second, 0).await, ItemState::Open);

    // Page 71's route wins: it ends SUCCESS, and its end writes nothing
    // into its crawl, stored and wiped.
    finished(r, &first, 0, None, DEADLINE + 200).await;
    let read = live(r, &first).await;
    let Some(Won::Done(result)) = decide::won(&read, DEADLINE + 300) else {
        panic!("won")
    };
    assert_eq!(result.status(), Ended::Success);
    store(r, &end(r, &read, &result, DEADLINE + 300).await.ended()).await;
    assert!(r.snapshot(first.id).await.is_none());
    assert!(r.snapshot(parent.id).await.is_none(), "not made again");
    assert_eq!(
        task_item(r, &parent).await,
        ItemState::Absent,
        "not handed back"
    );

    // Page 72 ends at its own deadline, with what it waited on.
    due(
        r,
        TaskDue::Deadline { task: second.id },
        second.deadline_at_ms,
    )
    .await;
    let read = live(r, &second).await;
    let result = r
        .tasks()
        .deadline_failure(&read, second.deadline_at_ms)
        .await;
    assert_eq!(error(&result).reason, FailureReason::Timeout);
    let ended = end(r, &read, &result, second.deadline_at_ms).await.ended();
    assert_eq!(r.cancelled(second.id).await, [0, 1], "its own routes stop");
    store(r, &ended).await;
    assert!(r.snapshot(second.id).await.is_none());
    assert!(r.snapshot(parent.id).await.is_none(), "not made again");
}

pub(super) async fn a_parent_set_to_end_keeps_its_result_whatever_child_ends_after(r: &impl Rig) {
    let (parent, [first, _]) = crawling(r).await;
    plan_child(r, &first, 1_500).await;
    let mut won = report(&first, 0, None);
    won.traffic_bytes = 300;
    step_finished(r, &won, 2_000).await;
    // The crawl is set to end, its store not written yet (its planner's
    // write to Postgres failed, say).
    let read = live(r, &parent).await;
    let result = closed(&parent, 2_100);
    let set = end(r, &read, &result, 2_100).await.ended();

    // Page 71 ends and is stored meanwhile: nothing of it is written into
    // the crawl, as for a crawl stored and wiped (no end, no traffic, no
    // hand-back), and the crawl is not offered for it.
    let read = live(r, &first).await;
    let Some(Won::Done(won)) = decide::won(&read, 2_200) else {
        panic!("won")
    };
    store(r, &end(r, &read, &won, 2_200).await.ended()).await;
    let task = live(r, &parent).await;
    assert!(task.child_ends.is_empty(), "no end recorded");
    assert_eq!(
        (task.traffic_bytes, task.ends),
        (set.traffic_bytes, set.ends),
        "no traffic added, no hand-back counted"
    );
    assert_eq!(task_item(r, &parent).await, ItemState::Absent);

    // When its store falls due, it is ended again with the result it was
    // set to end with, whatever the planner would end it with now, and
    // stored so.
    let due_at = 2_100 + STORE_WITHIN_MS;
    due(r, TaskDue::Store { task: parent.id }, due_at).await;
    assert_eq!(task_item(r, &parent).await, ItemState::Open);
    let read = live(r, &parent).await;
    let other = decide::failed(
        &parent,
        Failure::internal("another end"),
        TaskEnd::Unplanned,
        due_at,
    );
    let again = end(r, &read, &other, due_at).await.ended();
    assert_eq!(
        serde_json::to_value(held(&again)).unwrap(),
        serde_json::to_value(&result).unwrap(),
        "its closing turn's"
    );
    store(r, &again).await;
    assert!(r.snapshot(parent.id).await.is_none());
}

pub(super) async fn a_crawls_pace_is_one_entry_whose_due_hands_it_back(r: &impl Rig) {
    let (parent, _) = crawling(r).await;
    assert!(
        paces(r).await.is_empty(),
        "a turn that holds nothing back sets none"
    );

    // A turn its pace held a child back at sets its entry; a turn woken
    // before it is due (a child's end) sets the same, and no second one.
    let read = live(r, &parent).await;
    let pace = Some(5_000);
    assert_eq!(
        paced_turn(r, &read, r#"{"turn":2}"#, &[], 2_000, pace).await,
        Once::Now
    );
    let read = live(r, &parent).await;
    assert_eq!(
        paced_turn(r, &read, r#"{"turn":3}"#, &[], 3_000, pace).await,
        Once::Now
    );
    assert_eq!(paces(r).await, [(TaskDue::Pace { task: parent.id }, 5_000)]);
    assert_eq!(task_item(r, &parent).await, ItemState::Absent, "planned");

    // It falls due: the crawl is handed back, for a planner's turn to make
    // the child; a turn on what the planner read before is refused.
    let before = live(r, &parent).await;
    due(r, TaskDue::Pace { task: parent.id }, 5_000).await;
    let task = live(r, &parent).await;
    assert_eq!(task.ends, before.ends + 1, "an end counted");
    assert_eq!(task_item(r, &parent).await, ItemState::Open, "handed back");
    assert_eq!(
        paced_turn(r, &before, r#"{"turn":4}"#, &[], 5_100, None).await,
        Once::Before
    );
    let read = live(r, &parent).await;
    let made = [child(&parent, 73)];
    let next = Some(7_000);
    assert_eq!(
        paced_turn(r, &read, r#"{"turn":4}"#, &made, 5_200, next).await,
        Once::Now
    );
    assert_eq!(
        paces(r).await,
        [(TaskDue::Pace { task: parent.id }, 7_000)],
        "moved"
    );
    assert_eq!(
        task_item(r, &made[0]).await,
        ItemState::Open,
        "its child made"
    );

    // Set to end, its pace hands it back no more; stored, the entry is
    // taken out with its others.
    let read = live(r, &parent).await;
    let set = end(r, &read, &closed(&parent, 6_000), 6_000).await.ended();
    due(r, TaskDue::Pace { task: parent.id }, 7_000).await;
    let task = live(r, &parent).await;
    assert_eq!(task.ends, set.ends, "not handed back");
    assert_eq!(task_item(r, &parent).await, ItemState::Absent);
    store(r, &set).await;
    assert!(paces(r).await.is_empty(), "taken out with the crawl");
}

// ---- same requests follow one task -------------------------------------

/// Scrape `spec` made by the planner's own write at its creation (holding
/// the key of its request), then planned at 1 s: its first routes set.
async fn leading(r: &impl Rig, spec: &TaskSpec) {
    r.tasks().create(spec, spec.created_at_ms).await.unwrap();
    assert_eq!(
        r.tasks()
            .planned(spec, &first_routes(), 0, Counters::default(), 1_000)
            .await
            .unwrap(),
        Once::Now
    );
}

/// Task `n` of `spec`'s request, made at `at_ms` by the planner's own
/// write, with a deadline of its own later than `spec`'s.
async fn same_request(r: &impl Rig, spec: &TaskSpec, n: u128, at_ms: u64) -> TaskSpec {
    let same = TaskSpec {
        id: TaskId::from_u128(n),
        created_at_ms: at_ms,
        deadline_at_ms: at_ms + 2 * DEADLINE,
        ..spec.clone()
    };
    r.tasks().create(&same, at_ms).await.unwrap();
    same
}

/// The deadlines in the timetable.
async fn deadlines(r: &impl Rig) -> Vec<TaskDue> {
    r.timetable()
        .await
        .into_iter()
        .map(|(d, _)| d)
        .filter(|d| matches!(d, TaskDue::Deadline { .. }))
        .collect()
}

pub(super) async fn a_same_request_follows_the_open_task_of_it(r: &impl Rig) {
    let leader = spec(DEADLINE);
    leading(r, &leader).await;
    let follower = same_request(r, &leader, 8, 1_500).await;

    let made = live(r, &follower).await;
    assert_eq!(
        (made.status, made.leader, made.spec.deadline_at_ms),
        (Some(LiveState::Todo), Some(leader.id), DEADLINE),
        "todo, its deadline its leader's"
    );
    assert!(made.plan.is_none() && made.followers.is_empty());
    assert_eq!(
        task_item(r, &follower).await,
        ItemState::Absent,
        "no route of its own"
    );
    let led = live(r, &leader).await;
    assert_eq!(
        (led.leader, led.followers.as_slice()),
        (
            None,
            &[Follower {
                id: follower.id,
                created_at_ms: 1_500
            }][..]
        )
    );
    assert_eq!(
        deadlines(r).await,
        [TaskDue::Deadline { task: leader.id }],
        "the leader's alone"
    );

    // Another request (another format) makes a task of its own.
    let other = TaskSpec {
        id: TaskId::from_u128(9),
        formats: vec![TEXT_A.format, TEXT_B.format],
        ..leader.clone()
    };
    r.tasks().create(&other, 1_600).await.unwrap();
    let made = live(r, &other).await;
    assert_eq!((made.leader, made.spec.deadline_at_ms), (None, DEADLINE));
    assert_eq!(task_item(r, &other).await, ItemState::Open);
    assert!(
        deadlines(r)
            .await
            .contains(&TaskDue::Deadline { task: other.id })
    );
}

pub(super) async fn the_leaders_end_lets_its_request_go(r: &impl Rig) {
    let leader = spec(DEADLINE);
    leading(r, &leader).await;

    // A follower's own end leaves the request with its leader.
    let first = same_request(r, &leader, 8, 1_500).await;
    let read = live(r, &first).await;
    let lost = decide::failed(
        &first,
        decide::leader_lost(leader.id),
        TaskEnd::LeaderLost,
        1_600,
    );
    store(r, &end(r, &read, &lost, 1_600).await.ended()).await;
    let second = same_request(r, &leader, 9, 1_700).await;
    assert_eq!(live(r, &second).await.leader, Some(leader.id));

    // The leader set to end lets it go: the next request makes a task of
    // its own, which the one after follows.
    let read = live(r, &leader).await;
    let over = decide::failed(
        &leader,
        Failure::internal("over"),
        TaskEnd::Unplanned,
        2_000,
    );
    let ended = end(r, &read, &over, 2_000).await.ended();
    let third = same_request(r, &leader, 10, 2_100).await;
    let made = live(r, &third).await;
    assert_eq!(
        (made.leader, made.spec.deadline_at_ms),
        (None, third.deadline_at_ms)
    );
    assert_eq!(task_item(r, &third).await, ItemState::Open);
    let fourth = same_request(r, &leader, 11, 2_200).await;
    assert_eq!(live(r, &fourth).await.leader, Some(third.id));

    // The old leader's store ends its follower still open, and leaves the
    // request with the new leader.
    store(r, &ended).await;
    let ended_with = live(r, &second).await;
    let got = held(&ended_with);
    assert_eq!(
        (got.task_id(), got.status(), got.failure()),
        (second.id, Ended::Failed, over.failure())
    );
    let fifth = same_request(r, &leader, 12, 2_300).await;
    assert_eq!(live(r, &fifth).await.leader, Some(third.id));
}

pub(super) async fn the_leaders_store_ends_its_followers_with_its_result(r: &impl Rig) {
    let leader = spec(DEADLINE);
    leading(r, &leader).await;
    let followers = [
        same_request(r, &leader, 8, 1_500).await,
        same_request(r, &leader, 9, 1_600).await,
    ];

    // The leader's light route wins, having spent 300 bytes.
    let mut won = report(&leader, 0, None);
    won.traffic_bytes = 300;
    step_finished(r, &won, 2_000).await;
    let read = live(r, &leader).await;
    let Some(Won::Done(result)) = decide::won(&read, 2_100) else {
        panic!("won")
    };
    let ended = end(r, &read, &result, 2_100).await.ended();
    for f in &followers {
        assert!(live(r, f).await.result.is_none(), "not before it is stored");
    }
    store(r, &ended).await;
    assert!(r.snapshot(leader.id).await.is_none(), "stored and wiped");

    let stores = stores(r).await;
    for f in &followers {
        let task = live(r, f).await;
        let got = held(&task);
        assert_eq!(
            (got.task_id(), got.status(), got.artifacts(), got.failure()),
            (f.id, Ended::Success, result.artifacts(), None),
            "the leader's result, its storage keys"
        );
        assert_eq!(
            (task.status, task.leader, task.traffic_bytes),
            (Some(LiveState::Ending), Some(leader.id), 0),
            "no traffic spent"
        );
        assert!(task.plan.is_none() && task.attempts.is_empty());
        assert_eq!(task_item(r, f).await, ItemState::Open, "for a planner");
        assert!(
            stores
                .iter()
                .any(|(d, _)| *d == TaskDue::Store { task: f.id }),
            "its store due"
        );
    }

    // The planner writes and stores each as any task set to end.
    for f in &followers {
        let read = live(r, f).await;
        let set = end(r, &read, held(&read), 3_000).await.ended();
        assert_eq!(set.leader, Some(leader.id));
        store(r, &set).await;
        assert!(r.snapshot(f.id).await.is_none());
        assert_eq!(task_item(r, f).await, ItemState::Absent);
    }
}

pub(super) async fn a_crawls_child_follows_a_scrape_and_a_scrape_a_crawls_child(r: &impl Rig) {
    // Page n of the crawl, asked by a scrape of its own (task 100 + n).
    let page = |n: u128| TaskSpec {
        id: TaskId::from_u128(100 + n),
        parent: None,
        ..child(&crawl(), n)
    };
    let scrape = page(71);
    leading(r, &scrape).await;
    let (parent, [first, second]) = crawling(r).await;

    // Page 71 follows the scrape; page 72 leads.
    let follows = live(r, &first).await;
    assert_eq!(
        (follows.leader, follows.spec.parent),
        (Some(scrape.id), Some(parent.id))
    );
    assert_eq!(task_item(r, &first).await, ItemState::Absent);
    assert_eq!(live(r, &second).await.leader, None);
    assert_eq!(task_item(r, &second).await, ItemState::Open);
    let later = same_request(r, &page(72), 172, 1_200).await;
    assert_eq!(live(r, &later).await.leader, Some(second.id));

    // The scrape wins, its page redirected: page 71 ends with its result,
    // and its end reaches the crawl with where the page replied.
    let mut won = report(&scrape, 0, None);
    won.url = "https://b.example/71".into();
    step_finished(r, &won, 2_000).await;
    let read = live(r, &scrape).await;
    let Some(Won::Done(result)) = decide::won(&read, 2_100) else {
        panic!("won")
    };
    store(r, &end(r, &read, &result, 2_100).await.ended()).await;
    let read = live(r, &first).await;
    store(r, &end(r, &read, held(&read), 2_200).await.ended()).await;
    let heard = live(r, &parent).await.child_ends;
    assert_eq!(heard.len(), 1);
    assert_eq!(
        (
            heard[0].task_id,
            heard[0].status,
            heard[0].artifacts.as_slice(),
            heard[0].traffic_bytes
        ),
        (first.id, Ended::Success, result.artifacts(), 0)
    );
    assert_eq!(
        (heard[0].url.as_str(), heard[0].replied_url.as_deref()),
        (first.url.as_str(), Some("https://b.example/71")),
        "where its leader's page replied"
    );

    // Page 72 wins: the scrape of it ends with its result.
    plan_child(r, &second, 2_300).await;
    finished(r, &second, 0, None, 2_400).await;
    let read = live(r, &second).await;
    let Some(Won::Done(result)) = decide::won(&read, 2_500) else {
        panic!("won")
    };
    store(r, &end(r, &read, &result, 2_500).await.ended()).await;
    let ended_with = live(r, &later).await;
    let got = held(&ended_with);
    assert_eq!(
        (got.task_id(), got.status(), got.artifacts()),
        (later.id, Ended::Success, result.artifacts())
    );
}
