//! Pick -> decide -> plan or end, on the in-memory pool, task backend and records, with paused
//! time.

use nr_shared::model::Country;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use nr_shared::cancel::CancelSignal;
use nr_shared::model::{
    Artifact, CountryChoice, Ended, Failure, FailureReason, Format, LiveState, ParseRecord,
    ParseSpec, Plan, ScrapeJob, ScraperKind, SiteKeys, Step, StepId, StepRecord, StoredDocument,
    TaskEnd, TaskEnded, TaskId, TaskResult, TaskSpec, Timings, Verdict,
};
use nr_shared::pool::{self, Claimed, ItemState, PoolItem, PoolStore};
use nr_shared::producer::{Assignment, Conversion};
use nr_shared::proxy_pool::TokenDrop;
use nr_shared::stores::{BusError, Changes};
use nr_shared::tasks::{
    Counters, End, Ending, GiveUp, LiveTask, ParseEnd, ParseOffer, PickedParse, PickedStep,
    PlanWrite, StepItem, StepStart, Stored as Wiped, TaskDue, TaskStore, Traces, Turn, Win,
    WinDone, item_id,
};
use nr_shared::time::Clock;
use nr_testing::pool::MemoryPoolStore;
use nr_testing::tasks::{MemoryState, MemoryTaskStore};
use uuid::Uuid;

use super::*;
use crate::records::memory::MemoryRecords;
use crate::services::parent::files::sample::MemoryFiles;
use crate::services::search::sample::search_service;
use crate::services::site_walk::sample::site_walk_service;
use nr_testing::kinds::{heavy_a, light_a};

/// When the tests' clock starts (unix ms).
const START_MS: u64 = 1_700_000_000_000;

fn text_a() -> Format {
    Format::from_static("text-a")
}

fn spec(n: u128) -> TaskSpec {
    TaskSpec {
        id: Uuid::from_u128(n),
        type_spec: TaskTypeSpec::Scrape,
        parent: None,
        url: Some("https://a.example/p".into()),
        original_url: Some("https://a.example/p".into()),
        origin: Some("https://a.example".into()),
        formats: vec![text_a()],
        country: Country::from_static("US"),
        country_chosen: CountryChoice::Default,
        actions: vec![],
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: u64::MAX / 2,
        traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: 0,
        reply_to: None,
        max_age_ms: 0,
    }
}

/// Task `n`'s spec, for a sync request this planner holds.
fn sync_spec(n: u128) -> TaskSpec {
    TaskSpec {
        reply_to: Some("planner-1".into()),
        ..spec(n)
    }
}

fn step(id: u16, kind: ScraperKind) -> Step {
    Step {
        sheets: false,
        id,
        scraper: kind,
        class: nr_shared::model::EngineClass::Light,
        late_after_ms: None,
        exit_late_after_ms: None,
        proxy: None,
        route: nr_shared::model::Route::New,
        capture_session: false,
        timeout_ms: 5_000,
        offered_at_ms: 0,
        work: Assignment::default(),
    }
}

/// A light step whose document a parser makes the task's format of.
fn parsed_step(id: u16) -> Step {
    Step {
        work: Assignment {
            own: Vec::new(),
            conversions: vec![Conversion {
                parser: "parser-a".into(),
                content: nr_testing::formats::PAGE,
                formats: vec![text_a()],
            }],
        },
        ..step(id, light_a())
    }
}

/// A plan of `steps` for `spec`'s site.
fn plan(spec: &TaskSpec, steps: Vec<Step>) -> Plan {
    Plan {
        site: SiteKeys {
            origin: spec.origin.clone().unwrap(),
            template: None,
        },
        steps,
        heard: Vec::new(),
        late: None,
        planned_at_ms: 0,
        notes: Vec::new(),
        site_actions: None,
    }
}

/// What step `set` of the task reports.
fn step_record(spec: &TaskSpec, set: &Step, failure: Option<Failure>) -> StepRecord {
    let ok = failure.is_none();
    StepRecord {
        notes: Vec::new(),
        task_id: spec.id,
        step_id: set.id,
        scraper: set.scraper.clone(),
        instance: format!("{}-1", set.scraper),
        claimed_at_ms: 0,
        url: spec.url.clone().unwrap(),
        site: SiteKeys {
            origin: spec.origin.clone().unwrap(),
            template: None,
        },
        proxy_id: None,
        site_token: None,
        state: nr_shared::model::RouteState::New,
        identity: None,
        http_status: Some(200),
        verdict: ok.then(Verdict::whole),
        page_opened: ok,
        passed_check: None,
        stopped_on: None,
        failure,
        timings: Timings::default(),
        bytes: 1_000,
        traffic_bytes: 1_000,
        artifacts: Vec::new(),
        document: ok.then(|| StoredDocument {
            sheets: Vec::new(),
            content: nr_testing::formats::PAGE,
            storage_key: format!("d/{}/{}", spec.id, set.id),
            size: 1_000,
            charset: Some("utf-8".into()),
            snapshots: Vec::new(),
        }),
        session_captured: None,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
        loops: Vec::new(),
        late: None,
        served_from: None,
    }
}

/// What the parse `parse` records: its format made, or `failure`.
fn record(parse: &ParseSpec, failure: Option<Failure>) -> ParseRecord {
    let artifacts = match failure {
        Some(_) => Vec::new(),
        None => parse
            .formats
            .iter()
            .map(|format| Artifact {
                format: format.clone(),
                storage_key: format!("a/{}/{format}", parse.task_id),
                size: 10,
                content_type: "text/plain".into(),
            })
            .collect(),
    };
    ParseRecord {
        step_id: parse.step_id,
        parser: parse.parser.clone(),
        instance: "parser-a-1".into(),
        artifacts,
        duration_ms: 5,
        failure,
    }
}

/// Plans every new task the same way (light and heavy at once), except the task numbered 2.
#[derive(Default)]
struct Fixed {
    calls: AtomicUsize,
    read: AtomicU64,
    heard: std::sync::Mutex<Vec<usize>>,
}

#[async_trait]
impl PlanSource for Fixed {
    async fn plan(
        &self,
        spec: &TaskSpec,
        task: Option<&TaskSnapshot>,
    ) -> Result<Planned, PlanError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if spec.id == Uuid::from_u128(2) {
            return Ok(Planned::Fail(
                Failure::new(FailureReason::Engine, "no scraper"),
                TaskEnd::NoRoute,
            ));
        }
        Ok(
            match task.and_then(|t| Some((t.planned, t.plan.clone()?))) {
                Some((read, plan)) => {
                    self.read.store(read, Ordering::SeqCst);
                    let from = plan.steps.len();
                    Planned::Write {
                        plan,
                        from,
                        stored: None,
                    }
                }
                None => Planned::Write {
                    plan: plan(spec, vec![step(0, light_a()), step(1, heavy_a())]),
                    from: 0,
                    stored: None,
                },
            },
        )
    }

    fn ended(&self, task: &TaskSnapshot) {
        let recorded = task.parses.iter().filter(|p| p.record.is_some()).count();
        self.heard.lock().unwrap().push(recorded);
    }
}

/// The same result: [`TaskResult`] has no equality of its own.
fn same(a: &TaskResult, b: &TaskResult) -> bool {
    serde_json::to_value(a).unwrap() == serde_json::to_value(b).unwrap()
}

/// The one answer published: to which planner, and what.
fn answer(s: &MemoryState) -> (String, TaskResult) {
    assert_eq!(s.answers.len(), 1, "one answer");
    s.answers[0].clone()
}

fn task_item(id: Uuid) -> PoolItem {
    PoolItem {
        id: id.to_string(),
        tag: None,
    }
}

/// The pool, the task backend and the records in memory, and task management over them.
struct Stores {
    pool: Arc<MemoryPoolStore>,
    store: Arc<MemoryTaskStore>,
    records: Arc<MemoryRecords>,
    /// The worker's storage, which a parent's turns read and write.
    files: Arc<MemoryFiles>,
    tasks: Tasks,
}

impl Stores {
    fn new() -> Self {
        let pool = Arc::new(MemoryPoolStore::default());
        let store = Arc::new(MemoryTaskStore::with_pool(pool.clone()));
        let tasks = Tasks::new(store.clone(), Clock::simulated(START_MS));
        Self {
            pool,
            store,
            records: Arc::new(MemoryRecords::default()),
            files: Arc::new(MemoryFiles::default()),
            tasks,
        }
    }

    /// The intake, planning with `planner`.
    fn intake(&self, planner: Arc<dyn PlanSource>) -> Intake {
        Intake::new(
            self.tasks.clone(),
            planner,
            self.records.clone(),
            self.files.clone(),
            site_walk_service(self.files.clone()),
            search_service(self.files.clone()),
            crate::services::batch::sample::batch_service(),
        )
    }

    /// A task made as the planner makes it: its row, then the task in the task pool.
    async fn make(&self, spec: TaskSpec) {
        self.records.insert(&spec).await.unwrap();
        self.store.create_now(spec);
    }

    /// Task `id` as a planner's claim reads it.
    async fn picked(&self, id: TaskId) -> PickedTask {
        picked(&*self.store, id).await
    }

    /// Step `step` of task `id` reports `failure`, or its page whole and its document stored.
    async fn report(&self, id: TaskId, step: StepId, failure: Option<Failure>) {
        let start = TaskStore::step_start(&*self.store, id, step).await.unwrap();
        let (spec, plan) = (start.spec.clone().unwrap(), start.plan.clone().unwrap());
        let o = step_record(&spec, plan.step(step).unwrap(), failure);
        self.tasks.step_finished(&start, &o, 1).await.unwrap();
    }

    /// What the live task holds: its parses' specs.
    async fn parses(&self, id: TaskId) -> Vec<ParseSpec> {
        let task = TaskStore::snapshot(&*self.store, id)
            .await
            .unwrap()
            .unwrap();
        task.parses.into_iter().map(|p| p.spec).collect()
    }

    /// Whether task `id` is still live.
    fn live(&self, id: TaskId) -> bool {
        self.store.inspect(|s| s.tasks.contains_key(&id))
    }
}

/// Task `id` as a planner's claim reads it.
async fn picked(store: &dyn TaskStore, id: TaskId) -> PickedTask {
    PickedTask {
        id,
        task: store.snapshot(id).await.unwrap(),
    }
}

async fn wait_until(mut done: impl FnMut() -> bool) {
    for _ in 0..100 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("condition not reached");
}

#[tokio::test(start_paused = true)]
async fn picked_tasks_are_planned_and_their_routes_set_in_the_pools() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    for n in [1, 2] {
        t.make(spec(n)).await;
    }
    assert_eq!(t.pool.open_len(pool::TASKS), 2);
    // Picked from the pool, so no request is needed to hand it over.
    t.pool
        .offer_now(pool::TASKS, task_item(Uuid::from_u128(3)), 0);

    let shutdown = CancellationToken::new();
    let capacity = nr_testing::machine::places(4);
    let picker = tokio::spawn(run(intake.clone(), capacity, shutdown.clone()));
    let pool = t.pool.clone();
    wait_until(|| pool.open_len(pool::TASKS) == 0 && pool.claimed_len(pool::TASKS) == 0).await;
    shutdown.cancel();
    picker.await.unwrap();

    let id = Uuid::from_u128(1);
    let light = t.pool.claim_now(&pool::steps(&light_a()), &[], 10, 0);
    let heavy = t.pool.claim_now(&pool::steps(&heavy_a()), &[], 10, 0);
    assert_eq!(
        light,
        vec![PoolItem {
            id: item_id(id, 0),
            tag: None,
        }],
        "the step's id alone, untagged: no warm route, any instance's"
    );
    assert_eq!(heavy.len(), 1, "every route set at once");
    let task = TaskStore::task(&*t.store, id).await.unwrap().unwrap();
    assert_eq!(task.plan.unwrap().steps.len(), 2);
    t.store
        .inspect(|s| assert_eq!(s.tasks[&id].status, Some(LiveState::Running)));

    // The unservable task is ended failed.
    let unservable = Uuid::from_u128(2);
    let held = t.records.held(unservable).unwrap();
    assert_eq!(held.status(), Ended::Failed);
    assert_eq!(held.failure().unwrap().0.message, "no scraper");
    assert!(!t.live(unservable));
    t.store.inspect(|s| {
        let ended: Vec<TaskId> = s.ended.iter().map(|e| e.task_id).collect();
        assert_eq!(ended, vec![unservable]);
        assert!(!s.tasks.contains_key(&Uuid::from_u128(3)));
    });
    assert_eq!(planner.calls.load(Ordering::SeqCst), 2);
}

/// Plans like [`Fixed`], while another planner's write stored its plan first: heavy only.
struct Overtaken {
    tasks: Tasks,
}

#[async_trait]
impl PlanSource for Overtaken {
    async fn plan(
        &self,
        spec: &TaskSpec,
        task: Option<&TaskSnapshot>,
    ) -> Result<Planned, PlanError> {
        let theirs = plan(spec, vec![step(0, heavy_a())]);
        let once = self
            .tasks
            .planned(spec, &theirs, 0, Counters::default(), 0)
            .await
            .unwrap();
        assert_eq!(once, Once::Now);
        Fixed::default().plan(spec, task).await
    }

    fn ended(&self, _: &TaskSnapshot) {}
}

#[tokio::test(start_paused = true)]
async fn a_plan_written_first_by_another_planner_is_the_tasks() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Overtaken {
        tasks: t.tasks.clone(),
    }));
    t.make(spec(1)).await;
    let task = t.picked(Uuid::from_u128(1)).await;
    assert_eq!(intake.handle(&task).await.unwrap(), Handled::Removed);
    assert_eq!(
        t.pool.open_len(&pool::steps(&light_a())),
        0,
        "ours not written"
    );
    assert_eq!(t.pool.open_len(&pool::steps(&heavy_a())), 1, "theirs set");
}

#[tokio::test(start_paused = true)]
async fn a_task_planned_before_is_read_whole_and_written_against_that_read() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    let id = Uuid::from_u128(1);
    t.make(spec(1)).await;
    intake.handle(&t.picked(id).await).await.unwrap();
    assert_eq!(t.pool.open_len(pool::TASKS), 0);

    // Its scraper tells a route late, which hands the task back.
    assert!(TaskStore::late(&*t.store, id, 0, 1).await.unwrap());
    assert_eq!(t.pool.open_len(pool::TASKS), 1);
    assert_eq!(
        intake.handle(&t.picked(id).await).await.unwrap(),
        Handled::Removed
    );
    assert_eq!(
        planner.read.load(Ordering::SeqCst),
        1,
        "its plan written once"
    );
    assert_eq!(t.pool.open_len(pool::TASKS), 0, "the write took it out");
    t.store
        .inspect(|s| assert_eq!(s.tasks[&id].plan.as_ref().unwrap().steps.len(), 2));
}

#[tokio::test(start_paused = true)]
async fn a_task_that_is_gone_is_done_with() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    let gone = PickedTask {
        id: Uuid::from_u128(1),
        task: None,
    };
    assert_eq!(intake.handle(&gone).await.unwrap(), Handled::Done);
    assert_eq!(planner.calls.load(Ordering::SeqCst), 0);
}

/// A win sets the parse its document needs.
#[tokio::test(start_paused = true)]
async fn a_winner_waits_for_its_parse_then_ends_with_it_even_past_its_deadline() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    let spec = sync_spec(1);
    let id = spec.id;
    t.make(spec.clone()).await;
    let set = plan(&spec, vec![parsed_step(0)]);
    let once = t
        .tasks
        .planned(&spec, &set, 0, Counters::default(), 0)
        .await
        .unwrap();
    assert_eq!(once, Once::Now);
    t.report(id, 0, None).await;
    assert_eq!(t.pool.open_len(pool::TASKS), 1, "the win handed it back");

    assert_eq!(
        intake.handle(&t.picked(id).await).await.unwrap(),
        Handled::Removed
    );
    assert_eq!(planner.calls.load(Ordering::SeqCst), 0, "nothing planned");
    assert_eq!(t.pool.open_len(pool::TASKS), 0, "the write took it out");
    assert!(t.records.held(id).is_none(), "not ended");
    let parses = t.parses(id).await;
    assert_eq!(parses.len(), 1);

    t.tasks
        .parse_finished(&parses[0], &record(&parses[0], None), 2)
        .await
        .unwrap();
    t.tasks
        .run_due(&TaskDue::Deadline { task: id }, 3)
        .await
        .unwrap();
    let picked = t.picked(id).await;
    assert!(picked.task.as_ref().unwrap().deadline_passed);
    assert_eq!(intake.handle(&picked).await.unwrap(), Handled::Removed);

    let held = t.records.held(id).unwrap();
    assert_eq!(held.status(), Ended::Success);
    assert_eq!(held.scraper().cloned(), Some(light_a()));
    let made: Vec<&Format> = held.artifacts().iter().map(|a| &a.format).collect();
    assert_eq!(made, [&text_a()], "the parse's format");
    assert!(!t.live(id), "stored: its live data wiped");
    t.store.inspect(|s| {
        let (planner, answered) = answer(s);
        assert_eq!(planner, "planner-1");
        assert!(same(&answered, &held), "answered with what Postgres holds");
        assert_eq!(s.ended.len(), 1, "its end announced");
    });
    assert_eq!(planner.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        *planner.heard.lock().unwrap(),
        [1],
        "the planning heard it once, with its parse's record"
    );
}

/// The page was fetched, so no other route is taken.
#[tokio::test(start_paused = true)]
async fn a_parse_that_failed_fails_the_task_with_the_parsers_failure() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    let spec = spec(1);
    let id = spec.id;
    t.make(spec.clone()).await;
    let set = plan(&spec, vec![parsed_step(0)]);
    t.tasks
        .planned(&spec, &set, 0, Counters::default(), 0)
        .await
        .unwrap();
    t.report(id, 0, None).await;
    let parses = t.parses(id).await;
    let failure = Failure::new(FailureReason::Parser, "no main content");
    t.tasks
        .parse_finished(&parses[0], &record(&parses[0], Some(failure)), 2)
        .await
        .unwrap();

    assert_eq!(
        intake.handle(&t.picked(id).await).await.unwrap(),
        Handled::Removed
    );
    let held = t.records.held(id).unwrap();
    let error = held.failure().unwrap().0.clone();
    assert_eq!(held.status(), Ended::Failed);
    assert_eq!(error.reason, FailureReason::Parser);
    assert_eq!(error.message, "parser parser-a: no main content");
    assert_eq!(planner.calls.load(Ordering::SeqCst), 0, "no route added");
}

#[tokio::test(start_paused = true)]
async fn a_task_past_its_deadline_ends_failed_with_what_it_waited_on() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    let id = Uuid::from_u128(1);
    t.make(spec(1)).await;
    intake.handle(&t.picked(id).await).await.unwrap();
    t.tasks
        .run_due(&TaskDue::Deadline { task: id }, 3)
        .await
        .unwrap();

    assert_eq!(
        intake.handle(&t.picked(id).await).await.unwrap(),
        Handled::Removed
    );
    let held = t.records.held(id).unwrap();
    assert_eq!(held.status(), Ended::Failed);
    assert_eq!(held.failure().unwrap().0.reason, FailureReason::Timeout);
    assert_eq!(planner.calls.load(Ordering::SeqCst), 1, "planned once");
    t.store.inspect(|s| {
        let mut cancelled: Vec<StepId> = s
            .cancels
            .iter()
            .filter(|c| c.task_id == id)
            .map(|c| c.step_id)
            .collect();
        cancelled.sort_unstable();
        assert_eq!(cancelled, [0, 1], "its routes still out cancelled");
    });
}

/// A host name that does not resolve is the site's own reply: no other route is tried.
#[tokio::test(start_paused = true)]
async fn what_its_routes_showed_ends_the_task() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    let id = Uuid::from_u128(1);
    t.make(spec(1)).await;
    intake.handle(&t.picked(id).await).await.unwrap();
    let dns = Failure::new(FailureReason::NoSuchHost, "the host name does not resolve");
    t.report(id, 0, Some(dns)).await;

    assert_eq!(
        intake.handle(&t.picked(id).await).await.unwrap(),
        Handled::Removed
    );
    let held = t.records.held(id).unwrap();
    assert_eq!(held.status(), Ended::Failed);
    assert_eq!(held.failure().unwrap().0.reason, FailureReason::NoSuchHost);
    assert_eq!(planner.calls.load(Ordering::SeqCst), 1, "no route added");
}

/// A task set to end and not stored is ended again with the result it holds, written and stored.
#[tokio::test(start_paused = true)]
async fn a_task_set_to_end_before_is_stored_with_the_result_it_holds() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    let spec = sync_spec(1);
    let id = spec.id;
    t.make(spec.clone()).await;
    let earlier = nr_shared::tasks::decide::failed(
        &spec,
        Failure::new(FailureReason::Engine, "ended before"),
        TaskEnd::NoRoute,
        1,
    );
    let end = End {
        result: &earlier,
        plan: None,
        read: None,
        now_ms: 1,
    };
    let ending = TaskStore::end(&*t.store, &end).await.unwrap();
    assert!(matches!(ending, Ending::Ended { now: true, .. }));

    assert_eq!(
        intake.handle(&t.picked(id).await).await.unwrap(),
        Handled::Removed
    );
    assert!(same(&t.records.held(id).unwrap(), &earlier));
    assert!(!t.live(id));
    t.store.inspect(|s| assert!(same(&answer(s).1, &earlier)));
    assert_eq!(planner.calls.load(Ordering::SeqCst), 0);
}

/// The answer is what Postgres holds: here the end the worker's sweep wrote first.
#[tokio::test(start_paused = true)]
async fn a_task_postgres_holds_finished_is_answered_with_what_it_holds() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    let spec = sync_spec(2);
    let id = spec.id;
    t.make(spec.clone()).await;
    let swept = nr_shared::tasks::decide::failed(
        &spec,
        Failure::new(FailureReason::Timeout, "left unfinished"),
        TaskEnd::Deadline,
        1,
    );
    let written = TaskStore::snapshot(&*t.store, id).await.unwrap().unwrap();
    t.records.finished_before(written, swept.clone());

    assert_eq!(
        intake.handle(&t.picked(id).await).await.unwrap(),
        Handled::Removed
    );
    assert!(same(&t.records.held(id).unwrap(), &swept));
    assert!(!t.live(id));
    t.store.inspect(|s| assert!(same(&answer(s).1, &swept)));
}

/// Postgres not reached: the task stays set to end, its claim left, and its store, when due, offers
/// it again.
#[tokio::test(start_paused = true)]
async fn an_end_postgres_did_not_take_is_written_when_its_store_falls_due() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    let id = Uuid::from_u128(2);
    t.make(spec(2)).await;
    t.records.down(true);
    assert_eq!(intake.settle(t.picked(id).await).await, Handled::Left);
    assert!(t.records.held(id).is_none());
    t.store.inspect(|s| {
        let task = &s.tasks[&id];
        assert_eq!(task.result.as_ref().unwrap().status(), Ended::Failed);
        assert!(
            s.timetable
                .iter()
                .any(|(due, _)| *due == TaskDue::Store { task: id }),
            "its store due"
        );
    });

    t.records.down(false);
    t.tasks
        .run_due(&TaskDue::Store { task: id }, 30_001)
        .await
        .unwrap();
    assert_eq!(t.pool.open_len(pool::TASKS), 1, "offered again");
    assert_eq!(
        intake.handle(&t.picked(id).await).await.unwrap(),
        Handled::Removed
    );
    let held = t.records.held(id).unwrap();
    assert_eq!(held.failure().unwrap().0.message, "no scraper");
    assert!(!t.live(id));
}

/// No row for the task in Postgres, an invariant broken.
#[tokio::test(start_paused = true)]
async fn a_task_with_no_row_is_answered_with_that_failure_and_stored() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    let spec = sync_spec(2);
    let id = spec.id;
    t.store.create_now(spec);

    assert_eq!(
        intake.handle(&t.picked(id).await).await.unwrap(),
        Handled::Removed
    );
    assert!(t.records.held(id).is_none());
    assert!(!t.live(id));
    t.store.inspect(|s| {
        let (planner, answered) = answer(s);
        assert_eq!(planner, "planner-1");
        assert_eq!(answered.status(), Ended::Failed);
        let failure = answered.failure().unwrap().0.clone();
        assert_eq!(failure.reason, FailureReason::Storage);
        assert!(failure.message.contains("no row"), "{}", failure.message);
    });
}

/// The in-memory backend, except that storing a plan fails: Valkey is not reached.
struct PlansFail(Arc<MemoryTaskStore>);

fn down() -> BusError {
    BusError::Encode(serde_json::from_str::<u8>("valkey down").unwrap_err())
}

#[async_trait]
impl TaskStore for PlansFail {
    fn pool(&self) -> Arc<dyn PoolStore> {
        self.0.pool()
    }
    async fn create(
        &self,
        spec: &TaskSpec,
        parses: &[ParseOffer],
        now_ms: u64,
    ) -> Result<(), BusError> {
        self.0.create(spec, parses, now_ms).await
    }
    async fn statuses(&self, ids: &[TaskId]) -> Result<Vec<Option<LiveState>>, BusError> {
        self.0.statuses(ids).await
    }
    async fn snapshot(&self, id: TaskId) -> Result<Option<TaskSnapshot>, BusError> {
        self.0.snapshot(id).await
    }
    async fn states(&self, pool: &str, ids: &[String]) -> Result<Vec<ItemState>, BusError> {
        self.0.states(pool, ids).await
    }
    fn answers(&self, instance: &str, shutdown: CancellationToken) -> Changes<TaskResult> {
        self.0.answers(instance, shutdown)
    }
    async fn claim_tasks(
        &self,
        max: usize,
        now_ms: u64,
    ) -> Result<Vec<Claimed<PickedTask>>, BusError> {
        self.0.claim_tasks(max, now_ms).await
    }
    async fn claim_steps(
        &self,
        pool: &str,
        prefer: &[String],
        max: usize,
        now_ms: u64,
    ) -> Result<Vec<Claimed<PickedStep>>, BusError> {
        self.0.claim_steps(pool, prefer, max, now_ms).await
    }
    async fn claim_parses(
        &self,
        pool: &str,
        parser: &str,
        max: usize,
        now_ms: u64,
    ) -> Result<Vec<Claimed<PickedParse>>, BusError> {
        self.0.claim_parses(pool, parser, max, now_ms).await
    }
    async fn step_start(&self, id: TaskId, step: StepId) -> Result<StepStart, BusError> {
        self.0.step_start(id, step).await
    }
    async fn task(&self, id: TaskId) -> Result<Option<LiveTask>, BusError> {
        self.0.task(id).await
    }
    async fn turn(&self, _: TaskId, _: &Turn<'_>) -> Result<Once, BusError> {
        Err(down())
    }
    async fn planned(&self, _: TaskId, _: &PlanWrite<'_>) -> Result<Once, BusError> {
        Err(down())
    }
    async fn release(&self, id: TaskId, read: Counters, at_ms: u64) -> Result<Once, BusError> {
        self.0.release(id, read, at_ms).await
    }
    async fn end(&self, e: &End<'_>) -> Result<Ending, BusError> {
        self.0.end(e).await
    }
    async fn late(&self, id: TaskId, step: StepId, at_ms: u64) -> Result<bool, BusError> {
        self.0.late(id, step, at_ms).await
    }
    async fn won(&self, w: &Win<'_>) -> Result<Option<WinDone>, BusError> {
        self.0.won(w).await
    }
    async fn failed(
        &self,
        o: &StepRecord,
        item: StepItem<'_>,
        f: &Failure,
        p: &Plan,
        dead: Option<&str>,
        now_ms: u64,
    ) -> Result<Option<bool>, BusError> {
        self.0.failed(o, item, f, p, dead, now_ms).await
    }
    async fn give_up(&self, id: TaskId, g: &GiveUp<'_>) -> Result<Option<ItemState>, BusError> {
        self.0.give_up(id, g).await
    }
    async fn parsed(&self, e: &ParseEnd<'_>) -> Result<Once, BusError> {
        self.0.parsed(e).await
    }
    async fn deadline(&self, id: TaskId, now_ms: u64) -> Result<Once, BusError> {
        self.0.deadline(id, now_ms).await
    }
    async fn store_due(&self, id: TaskId, now_ms: u64) -> Result<(), BusError> {
        self.0.store_due(id, now_ms).await
    }
    async fn pace(&self, id: TaskId, now_ms: u64) -> Result<Once, BusError> {
        self.0.pace(id, now_ms).await
    }
    async fn leave(&self, t: Traces) -> Result<(), BusError> {
        self.0.leave(t).await
    }
    fn cancels(&self, shutdown: CancellationToken) -> Changes<CancelSignal> {
        self.0.cancels(shutdown)
    }
    async fn stopped(&self, running: &[CancelSignal]) -> Result<Vec<bool>, BusError> {
        self.0.stopped(running).await
    }
    async fn stored(&self, s: &Wiped<'_>) -> Result<(), BusError> {
        self.0.stored(s).await
    }
    fn ended(&self, shutdown: CancellationToken) -> Changes<TaskEnded> {
        self.0.ended(shutdown)
    }
    async fn offer_background(
        &self,
        item: StepItem<'_>,
        job: &ScrapeJob,
        at_ms: u64,
        now_ms: u64,
    ) -> Result<bool, BusError> {
        self.0.offer_background(item, job, at_ms, now_ms).await
    }
    async fn background_reported(
        &self,
        o: &StepRecord,
        item: StepItem<'_>,
        drop: Option<&TokenDrop>,
    ) -> Result<(), BusError> {
        self.0.background_reported(o, item, drop).await
    }
    async fn background_result(&self, id: TaskId) -> Result<Option<StepRecord>, BusError> {
        self.0.background_result(id).await
    }
    fn background_results(&self, shutdown: CancellationToken) -> Changes<TaskId> {
        self.0.background_results(shutdown)
    }
    async fn remove_background(&self, job_id: TaskId, item: StepItem<'_>) -> Result<(), BusError> {
        self.0.remove_background(job_id, item).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_task_whose_planning_keeps_failing_fails_at_once_with_the_error() {
    let store = Arc::new(MemoryTaskStore::default());
    let records = Arc::new(MemoryRecords::default());
    let intake = Intake::new(
        Tasks::new(
            Arc::new(PlansFail(store.clone())),
            Clock::simulated(START_MS),
        ),
        Arc::new(Fixed::default()),
        records.clone(),
        Arc::new(MemoryFiles::default()),
        site_walk_service(Arc::default()),
        search_service(Arc::default()),
        crate::services::batch::sample::batch_service(),
    );
    let id = Uuid::from_u128(1);
    records.insert(&spec(1)).await.unwrap();
    store.create_now(spec(1));
    assert_eq!(
        intake.settle(picked(&*store, id).await).await,
        Handled::Removed
    );
    let result = records.held(id).unwrap();
    let error = result.failure().unwrap().0.clone();
    assert_eq!(
        (result.status(), error.reason),
        (Ended::Failed, FailureReason::Unavailable)
    );
    assert!(
        error.message.contains("the planner could not plan it"),
        "{}",
        error.message
    );
    store.inspect(|s| assert!(!s.tasks.contains_key(&id), "stored"));
}

/// A planner whose stores cannot be read: Valkey is not reached.
#[derive(Default)]
struct StoresDown {
    calls: AtomicUsize,
}

#[async_trait]
impl PlanSource for StoresDown {
    async fn plan(&self, _: &TaskSpec, _: Option<&TaskSnapshot>) -> Result<Planned, PlanError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(PlanError::new("the seeds could not be read", down()))
    }

    fn ended(&self, _: &TaskSnapshot) {}
}

/// A store a planning reads that cannot be read is no empty store.
#[tokio::test(start_paused = true)]
async fn a_store_not_read_fails_the_planning_and_after_its_tries_the_task() {
    let t = Stores::new();
    let planner = Arc::new(StoresDown::default());
    let intake = t.intake(planner.clone());
    let id = Uuid::from_u128(1);
    t.make(spec(1)).await;
    intake.settle(t.picked(id).await).await;
    assert_eq!(planner.calls.load(Ordering::SeqCst), TRIES as usize);
    let result = t.records.held(id).unwrap();
    let error = result.failure().unwrap().0.clone();
    assert_eq!(result.status(), Ended::Failed);
    assert!(
        error.message.contains("the seeds could not be read"),
        "{}",
        error.message
    );
    let written = t.records.written(id).unwrap();
    assert!(written.plan.is_none(), "nothing planned");
}

/// A crawl's and a map's picks, and their children still open running on after them.
mod parent;

/// Parse task `n` of an uploaded page, asking text-a of parser-a, for a sync request this planner
/// holds, with the file it was made of.
fn parse_task(n: u128) -> (TaskSpec, nr_shared::model::UploadSpec) {
    let id = Uuid::from_u128(n);
    let file = nr_shared::model::UploadSpec {
        name: Some("page.html".into()),
        kind: nr_testing::formats::PAGE,
        content_type: "text/html; charset=utf-8".into(),
        charset: Some("utf-8".into()),
        size: 4,
        storage_key: format!("a/20231114/{id}/0/content.html"),
    };
    let spec = TaskSpec {
        type_spec: TaskTypeSpec::Parse(file.clone()),
        url: None,
        original_url: None,
        origin: None,
        traffic_limit_bytes: 0,
        ..sync_spec(n)
    };
    (spec, file)
}

/// Parse task `n` made as the planner makes it: its row, then the task with its parses set.
async fn make_parse_task(t: &Stores, n: u128) -> TaskSpec {
    let (spec, file) = parse_task(n);
    let conversions = [Conversion {
        parser: "parser-a".into(),
        content: nr_testing::formats::PAGE,
        formats: vec![text_a()],
    }];
    t.records.insert(&spec).await.unwrap();
    t.tasks
        .create_parsing(&spec, &file, &conversions, START_MS)
        .await
        .unwrap();
    spec
}

#[tokio::test(start_paused = true)]
async fn a_parse_task_is_made_with_its_parses_and_ends_with_what_they_made() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    let spec = make_parse_task(&t, 1).await;
    let id = spec.id;
    assert_eq!(t.pool.open_len(pool::TASKS), 0, "no planner is asked of it");
    assert_eq!(
        t.store.inspect(|s| s.tasks[&id].status),
        Some(LiveState::Running)
    );
    let parses = t.parses(id).await;
    assert_eq!(parses.len(), 1);
    let parse = &parses[0];
    assert_eq!(
        (
            parse.step_id,
            parse.parser.as_str(),
            parse.url.as_deref(),
            parse.storage_key.as_str(),
            parse.charset.as_deref(),
        ),
        (
            0,
            "parser-a",
            None,
            format!("a/20231114/{id}/0/content.html").as_str(),
            Some("utf-8"),
        ),
        "the uploaded file, which has no address"
    );
    assert_eq!(t.pool.open_len(&pool::parses("parser-a")), 1);

    t.tasks
        .parse_finished(parse, &record(parse, None), 2)
        .await
        .unwrap();
    assert_eq!(t.pool.open_len(pool::TASKS), 1, "its parse handed it back");
    assert_eq!(
        intake.handle(&t.picked(id).await).await.unwrap(),
        Handled::Removed
    );
    let held = t.records.held(id).unwrap();
    assert_eq!(held.status(), Ended::Success);
    assert_eq!(held.scraper(), None, "no scraper made it");
    let made: Vec<&Format> = held.artifacts().iter().map(|a| &a.format).collect();
    assert_eq!(made, [&text_a()]);
    assert!(!t.live(id), "stored: its live data wiped");
    t.store.inspect(|s| {
        let (planner, answered) = answer(s);
        assert_eq!(planner, "planner-1");
        assert!(same(&answered, &held));
        assert!(s.ended.is_empty(), "no route of a site to learn of");
    });
    assert_eq!(planner.calls.load(Ordering::SeqCst), 0, "nothing planned");
}

/// Parse task `n` made as the planner makes it, with a parse for parser-a (text-a) and one for
/// parser-b (text-b): its spec and its parses.
async fn make_two_parse_task(t: &Stores, n: u128) -> (TaskSpec, Vec<ParseSpec>) {
    let (spec, file) = parse_task(n);
    let conversions = [
        Conversion {
            parser: "parser-a".into(),
            content: nr_testing::formats::PAGE,
            formats: vec![text_a()],
        },
        Conversion {
            parser: "parser-b".into(),
            content: nr_testing::formats::PAGE,
            formats: vec![Format::from_static("text-b")],
        },
    ];
    t.records.insert(&spec).await.unwrap();
    t.tasks
        .create_parsing(&spec, &file, &conversions, START_MS)
        .await
        .unwrap();
    let parses = t.parses(spec.id).await;
    (spec, parses)
}

#[tokio::test(start_paused = true)]
async fn a_parse_task_waits_for_every_parse() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    let (spec, parses) = make_two_parse_task(&t, 1).await;
    t.tasks
        .parse_finished(&parses[0], &record(&parses[0], None), 2)
        .await
        .unwrap();
    assert_eq!(
        intake.handle(&t.picked(spec.id).await).await.unwrap(),
        Handled::Removed,
        "the other parse still runs: let go"
    );
    assert_eq!(t.pool.open_len(pool::TASKS), 0, "the write took it out");
    assert!(t.records.held(spec.id).is_none(), "not ended");
    assert!(t.live(spec.id));
}

/// The second parse records while a planner holds the task, reading it still out: the planner's
/// letting go offers the task again, so it ends then, not at its deadline.
#[tokio::test(start_paused = true)]
async fn a_parse_that_records_while_its_task_is_weighed_brings_it_back() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    let (spec, parses) = make_two_parse_task(&t, 1).await;
    t.tasks
        .parse_finished(&parses[0], &record(&parses[0], None), 2)
        .await
        .unwrap();
    let claimed = TaskStore::claim_tasks(&*t.store, 10, 2).await.unwrap();
    assert_eq!(claimed.len(), 1, "a planner holds it");
    let read = t.picked(spec.id).await;
    t.tasks
        .parse_finished(&parses[1], &record(&parses[1], None), 3)
        .await
        .unwrap();
    assert_eq!(
        t.pool.open_len(pool::TASKS),
        0,
        "its hand-back finds it held"
    );

    assert_eq!(intake.handle(&read).await.unwrap(), Handled::Removed);
    assert!(
        t.records.held(spec.id).is_none(),
        "not ended on what it read"
    );
    assert_eq!(
        t.pool.open_len(pool::TASKS),
        1,
        "offered again for the parse that came since"
    );
    assert_eq!(
        intake.handle(&t.picked(spec.id).await).await.unwrap(),
        Handled::Removed
    );
    assert_eq!(t.records.held(spec.id).unwrap().status(), Ended::Success);
}

#[tokio::test(start_paused = true)]
async fn a_parse_task_whose_parse_failed_fails_with_the_parsers_failure() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    let spec = make_parse_task(&t, 1).await;
    let parses = t.parses(spec.id).await;
    let failure = Failure::new(FailureReason::Parser, "the document is encrypted");
    t.tasks
        .parse_finished(&parses[0], &record(&parses[0], Some(failure)), 2)
        .await
        .unwrap();
    assert_eq!(
        intake.handle(&t.picked(spec.id).await).await.unwrap(),
        Handled::Removed
    );
    let held = t.records.held(spec.id).unwrap();
    let (error, ended) = held.failure().unwrap();
    assert_eq!(*ended, TaskEnd::Parse);
    assert_eq!(error.reason, FailureReason::Parser);
    assert_eq!(error.message, "parser parser-a: the document is encrypted");
}

#[tokio::test(start_paused = true)]
async fn a_parse_task_past_its_deadline_fails_naming_its_parse() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    let spec = make_parse_task(&t, 1).await;
    t.tasks
        .run_due(&TaskDue::Deadline { task: spec.id }, 3)
        .await
        .unwrap();
    assert_eq!(
        intake.handle(&t.picked(spec.id).await).await.unwrap(),
        Handled::Removed
    );
    let held = t.records.held(spec.id).unwrap();
    let (error, ended) = held.failure().unwrap();
    assert_eq!(*ended, TaskEnd::Deadline);
    assert_eq!(error.reason, FailureReason::Timeout);
    assert!(
        error.message.contains("the parse of the uploaded file"),
        "{}",
        error.message
    );
    t.store.inspect(|s| {
        assert!(
            s.cancels
                .iter()
                .any(|c| c.task_id == spec.id && c.step_id == 0),
            "its parse cancelled"
        );
    });
}
