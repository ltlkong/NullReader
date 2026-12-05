//! Each entry of the tasks' timetable as the worker runs it when it falls due, on task management
//! in memory, every time given as an argument.

use std::sync::Arc;

use nr_shared::model::{
    CountryChoice, Ended, EngineClass, FailureReason, FormatSpec, Plan, SiteKeys, Step, StepRecord,
    StoredDocument, TaskEnd, TaskSpec, Timings, Verdict,
};
use nr_shared::pool::{self, ItemState};
use nr_shared::producer::{Assignment, Conversion};
use nr_shared::tasks::decide::{self, Won};
use nr_shared::tasks::{Ending, STORE_WITHIN_MS, TaskSnapshot, TaskStore, lease_end};
use nr_testing::kinds::light_a;
use nr_testing::tasks::MemoryTaskStore;
use uuid::Uuid;

use super::*;

const DOC: FormatSpec = nr_testing::formats::DOC;
const TEXT_A: FormatSpec = nr_testing::formats::TEXT_A;
const PARSER: &str = "parser-a";
const CREATED: u64 = 1_000;

struct World {
    store: Arc<MemoryTaskStore>,
    tasks: Tasks,
    spec: TaskSpec,
}

/// A task asking for the document and the text a parser makes of it, as the planner made it.
fn world() -> World {
    let store = Arc::new(MemoryTaskStore::default());
    let tasks = Tasks::new(store.clone(), nr_shared::time::Clock::simulated(CREATED));
    let spec = TaskSpec {
        id: Uuid::from_u128(9),
        type_spec: nr_shared::model::TaskTypeSpec::Scrape,
        parent: None,
        url: "https://a.example/p".into(),
        original_url: "https://a.example/p".into(),
        origin: "https://a.example".into(),
        formats: vec![TEXT_A.format, DOC.format],
        country: "US".into(),
        country_chosen: CountryChoice::Default,
        actions: Vec::new(),
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: CREATED + 60_000,
        traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: CREATED,
        reply_to: None,
    };
    store.create_now(spec.clone());
    World { store, tasks, spec }
}

impl World {
    fn snapshot(&self) -> TaskSnapshot {
        self.store
            .inspect(|s| s.tasks[&self.spec.id].snapshot())
            .unwrap()
    }

    /// Where the task stands in the task pool.
    fn in_task_pool(&self) -> ItemState {
        self.store
            .memory_pool()
            .state_of(pool::TASKS, &self.spec.id.to_string())
    }

    /// A planner claims the task.
    fn claim(&self, now_ms: u64) {
        let claimed = self
            .store
            .memory_pool()
            .claim_now(pool::TASKS, &[], 1, now_ms);
        assert_eq!(claimed.len(), 1);
    }

    /// The planner sets one route, at `CREATED + 10`, with 20 s of its own.
    async fn plan(&self) {
        let step = Step {
            id: 0,
            scraper: light_a(),
            class: EngineClass::Light,
            proxy: None,
            route: nr_shared::model::Route::New,
            capture_session: false,
            timeout_ms: 20_000,
            late_after_ms: None,
            offered_at_ms: 0,
            work: Assignment {
                own: vec![DOC.format],
                conversions: vec![Conversion {
                    parser: PARSER.into(),
                    content: nr_testing::formats::PAGE,
                    formats: vec![TEXT_A.format],
                }],
            },
        };
        let plan = Plan {
            site: SiteKeys {
                origin: "https://a.example".into(),
                template: None,
            },
            steps: vec![step],
            heard: Vec::new(),
            late: None,
            planned_at_ms: CREATED + 10,
            notes: Vec::new(),
            site_actions: None,
        };
        let read = self.snapshot();
        self.tasks
            .planned(&self.spec, &plan, 0, read.counters(), CREATED + 10)
            .await
            .unwrap();
    }

    /// The route wins: it stored the document, for itself and for the parse its win sets.
    async fn win(&self, now_ms: u64) {
        let key = nr_shared::storage_key::artifact(self.spec.id, 0, &DOC);
        let artifact = nr_shared::model::Artifact {
            storage_key: key.clone(),
            format: DOC.format,
            size: 10,
            content_type: DOC.content_type.into(),
        };
        let o = StepRecord {
            task_id: self.spec.id,
            step_id: 0,
            scraper: light_a(),
            instance: "scraper-light-a-1".into(),
            claimed_at_ms: CREATED + 20,
            url: self.spec.url.clone(),
            site: SiteKeys {
                origin: "https://a.example".into(),
                template: None,
            },
            proxy_id: None,
            sticky_session: false,
            state: nr_shared::model::RouteState::New,
            identity: None,
            http_status: Some(200),
            verdict: Some(Verdict::whole()),
            page_opened: true,
            failure: None,
            timings: Timings {
                total_ms: now_ms - CREATED - 20,
                ..Timings::default()
            },
            bytes: 10,
            traffic_bytes: 0,
            artifacts: vec![artifact],
            document: Some(StoredDocument {
                content: nr_testing::formats::PAGE,
                storage_key: key,
                size: 10,
                charset: Some("utf-8".into()),
                snapshots: Vec::new(),
            }),
            session_captured: None,
            capture_failure: None,
            answer: None,
            requests: None,
            not_made: Vec::new(),
        };
        let start = self.store.step_start(self.spec.id, 0).await.unwrap();
        self.tasks.step_finished(&start, &o, now_ms).await.unwrap();
    }

    /// The entries in the timetable, with when each is due.
    fn timetable(&self) -> Vec<(TaskDue, u64)> {
        self.store.inspect(|s| s.timetable.clone())
    }
}

#[tokio::test]
async fn the_deadline_is_marked_once_and_the_task_handed_back_from_its_planner() {
    let w = world();
    w.claim(CREATED + 5);
    let due = TaskDue::Deadline { task: w.spec.id };
    wake(&w.tasks, &due, w.spec.deadline_at_ms).await.unwrap();
    let read = w.snapshot();
    assert!(read.deadline_passed);
    assert_eq!(read.ends, 1);
    assert!(read.result.is_none(), "the planner ends it, not the worker");
    assert_eq!(
        w.in_task_pool(),
        ItemState::Open,
        "the planner's claim let go"
    );
    // Run again (a timetable that delivered it twice): nothing more.
    wake(&w.tasks, &due, w.spec.deadline_at_ms + 1)
        .await
        .unwrap();
    assert_eq!(w.snapshot().ends, 1);
}

#[tokio::test]
async fn a_step_no_scraper_took_by_its_lease_end_is_given_up() {
    let w = world();
    w.plan().await;
    assert_eq!(w.in_task_pool(), ItemState::Absent, "planned");
    let due = TaskDue::ScrapeLease {
        task: w.spec.id,
        step: 0,
    };
    wake(&w.tasks, &due, lease_end(CREATED + 10 + 20_000))
        .await
        .unwrap();
    let read = w.snapshot();
    let given_up: Vec<_> = read
        .given_up
        .iter()
        .map(|g| (g.step_id, g.failure.reason))
        .collect();
    assert_eq!(given_up, vec![(0, FailureReason::NotTaken)]);
    assert!(read.result.is_none());
    assert_eq!(w.in_task_pool(), ItemState::Open, "handed back");
}

#[tokio::test]
async fn a_parse_no_parser_reported_by_its_lease_end_is_given_up_failed() {
    let w = world();
    w.plan().await;
    w.win(CREATED + 500).await;
    assert!(matches!(
        decide::won(&w.snapshot(), CREATED + 500),
        Some(Won::Parsing)
    ));
    let due = TaskDue::ParseLease {
        task: w.spec.id,
        step: 0,
        parser: PARSER.into(),
    };
    wake(&w.tasks, &due, lease_end(w.spec.deadline_at_ms))
        .await
        .unwrap();
    let read = w.snapshot();
    let record = read.parses[0].record.as_ref().expect("given up");
    assert_eq!(record.instance, None);
    assert_eq!(record.duration_ms, None);
    assert_eq!(
        record.failure.as_ref().map(|f| f.reason),
        Some(FailureReason::NotTaken),
        "no parser took it"
    );
    assert_eq!(w.in_task_pool(), ItemState::Open, "handed back");
    let Some(Won::Done(result)) = decide::won(&read, lease_end(w.spec.deadline_at_ms)) else {
        panic!("every parse recorded");
    };
    assert_eq!(result.status(), Ended::Failed);
}

#[tokio::test]
async fn a_task_set_to_end_and_not_stored_is_offered_again_and_its_store_set_again() {
    let w = world();
    let read = w.snapshot();
    let failure = nr_shared::model::Failure::internal("not planned");
    let result = decide::failed(&w.spec, failure, TaskEnd::Unplanned, CREATED + 20);
    let ending = w
        .tasks
        .end(&read, None, &result, CREATED + 20)
        .await
        .unwrap();
    assert!(matches!(ending, Ending::Ended { now: true, .. }));
    // The planner that set it to end died before it stored it.
    assert_eq!(w.in_task_pool(), ItemState::Absent);
    let at = CREATED + 20 + STORE_WITHIN_MS;
    let due = TaskDue::Store { task: w.spec.id };
    wake(&w.tasks, &due, at).await.unwrap();
    assert_eq!(w.in_task_pool(), ItemState::Open, "offered again");
    assert!(
        w.timetable().contains(&(due.clone(), at + STORE_WITHIN_MS)),
        "{:?}",
        w.timetable()
    );
    // Stored meanwhile (its live data gone): nothing to do.
    w.store.wipe(w.spec.id);
    wake(&w.tasks, &due, at + STORE_WITHIN_MS).await.unwrap();
    assert_eq!(w.in_task_pool(), ItemState::Absent);
}

/// What the entries' runner is told of a store not reached: run it again.
#[test]
fn a_store_not_reached_is_run_again() {
    let failed = sched::Failed::from(nr_shared::bus::BusError::Unreached("refused".into()));
    assert!(matches!(failed, sched::Failed::Unreached(_)), "{failed:?}");
}
