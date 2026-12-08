//! Route by route, from the registry to the step pools.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use strum::VariantArray as _;

use async_trait::async_trait;
use nr_shared::held::budget::SiteHoldings;
use nr_shared::model::{
    Action, CountryChoice, Ended, ExitPlace, Feature, Format, FormatSpec, ProxyKind, Route,
    RouteState, SessionRef, StepRecord, TaskEnd, TaskResult, UrlPlace, Verb,
};
use nr_shared::pool::{self, ItemState};
use nr_shared::producer::Declaration;
use nr_shared::proxy_pool::choice::{ChoiceConfig, Exits};
use nr_shared::registry::{Needs, Snapshot};
use nr_shared::tasks::{PickedTask, TaskStore, Tasks, item_id};
use nr_shared::time::Clock;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};
use nr_testing::pool::MemoryPoolStore;
use nr_testing::proxy_pool::MemoryProxyStore;
use nr_testing::tasks::MemoryTaskStore;
use uuid::Uuid;

use super::*;
use crate::records::Records;
use crate::records::memory::MemoryRecords;
use crate::services::choice::sample::sessions::{kept_exit, pooled};
use crate::services::choice::sample::{judged, kind_row, seed, whole};
use crate::services::intake::{Intake, PlanError, PlanSource};
use crate::services::planning::capabilities::{self, Rungs};

const DOC: FormatSpec = FormatSpec::new("doc-a", "html", "text/html", true);
/// When the task is created, and how long it has.
const T0: u64 = 1_000_000;
const BUDGET: u64 = 120_000;

/// Plans from a registry and a ladder alone.
struct Planner {
    snap: Snapshot,
    ladder: Ladder,
    exits: Exits,
    seeds: Vec<ProxyCandidate>,
    learned: Learned,
    given: Option<SiteActions>,
    full: Vec<ScraperKind>,
    sessions: Vec<Arc<PooledSession>>,
    kept: Option<Kept>,
    /// Binds each step to its seed.
    proxies: ProxyPool,
    now: AtomicU64,
}

#[async_trait]
impl PlanSource for Planner {
    async fn plan(
        &self,
        spec: &TaskSpec,
        task: Option<&TaskSnapshot>,
    ) -> Result<Planned, PlanError> {
        let site_actions = match task.and_then(|t| t.plan.as_ref()) {
            Some(plan) => plan.site_actions.clone(),
            None => self.given.clone(),
        };
        let actions = site_actions
            .as_ref()
            .map_or(&spec.actions, |given| &given.steps);
        let kinds = capabilities::candidates(
            &self.snap,
            &spec.formats,
            actions,
            Rungs::Ladder(&self.ladder),
            self.exits,
        );
        let kinds = match kinds {
            Ok(kinds) => kinds,
            Err(failure) => return Ok(Planned::Fail(failure, TaskEnd::NoRoute)),
        };
        let kinds: Vec<Kind> = kinds
            .into_iter()
            .map(|serving| Kind {
                accepts_proxy: self.snap.kind_accepts(&serving.scraper, Feature::Proxy),
                accepts_session: self.snap.kind_accepts(&serving.scraper, Feature::Session),
                session: None,
                warm: None,
                full: self.full.contains(&serving.scraper),
                rung: serving.rung,
                class: serving.class,
                scraper: serving.scraper,
            })
            .collect();
        let lend = |_: &ScraperKind, _: EngineClass, _: bool, dead: &[String]| {
            self.sessions
                .iter()
                .find(|s| !dead.iter().any(|key| key == s.storage_key()))
                .cloned()
        };
        let now = self.now.load(Ordering::SeqCst);
        let pick = Pick {
            spec,
            task,
            site: SiteKeys {
                origin: spec.origin.clone().unwrap(),
                template: None,
            },
            site_actions,
            kinds,
            lend: &lend,
            ladder: &self.ladder,
            seeds: &self.seeds,
            exits: self.exits,
            learned: &self.learned,
            limit: 60,
            seed_limit: 8,
            lifetime_ms: None,
            sessions_left_out: None,
            work: &[],
            now_ms: now,
            budget_ms: spec.deadline_at_ms.saturating_sub(now),
            kept: self.kept.clone(),
            cached: None,
            proxies: &self.proxies,
        };
        planned(pick)
            .await
            .map_err(|e| PlanError::new("a step could not be bound to its seed", e))
    }

    fn ended(&self, _: &TaskSnapshot) {}
}

fn kind(name: &str) -> ScraperKind {
    ScraperKind::parse(name).unwrap()
}

/// A registry of `light-a` and the given heavy kinds.
fn registry(heavy: &[ScraperKind]) -> Snapshot {
    let mut snap = Snapshot::default();
    let light = Declaration::scraper(
        EngineClass::Light,
        vec![Feature::Session],
        vec![nr_testing::formats::PAGE],
        vec![DOC],
    );
    snap.scrapers.insert(light_a(), light);
    for kind in heavy {
        let browser = Declaration::scraper(
            EngineClass::Heavy,
            vec![Feature::Session],
            vec![nr_testing::formats::PAGE],
            vec![DOC],
        );
        snap.scrapers.insert(kind.clone(), browser);
    }
    snap
}

/// light-a, heavy-a and heavy-b, on the ladder in that order.
fn ladder() -> Ladder {
    Ladder(vec![light_a(), heavy_a(), heavy_b()])
}

/// What a task is planned over.
struct Over {
    snap: Snapshot,
    ladder: Ladder,
    exits: Exits,
    seeds: Vec<ProxyCandidate>,
    learned: Learned,
    given: Option<SiteActions>,
    full: Vec<ScraperKind>,
    sessions: Vec<Arc<PooledSession>>,
    /// What the task keeps back for its parse.
    kept: Option<Kept>,
    /// The task's country and how it was chosen.
    country: (Country, CountryChoice),
}

impl Over {
    /// `snap` on `ladder`, to a site to go to directly with no seed, nothing known of it, every
    /// kind with a free place, no session.
    fn site(snap: Snapshot, ladder: Ladder) -> Over {
        Over {
            snap,
            ladder,
            exits: Exits::Direct,
            seeds: Vec::new(),
            learned: Learned::default(),
            given: None,
            full: Vec::new(),
            sessions: Vec::new(),
            kept: None,
            country: (Country::from_static("US"), CountryChoice::Default),
        }
    }

    /// A task over this, picked the first time when it is made.
    async fn first_pick(self) -> Run {
        self.first_pick_at(T0).await
    }

    /// A task over this, made at `T0` and picked the first time at `at_ms`.
    async fn first_pick_at(self, at_ms: u64) -> Run {
        let pool = Arc::new(MemoryPoolStore::default());
        let store = Arc::new(MemoryTaskStore::with_pool(pool.clone()));
        let tasks = Tasks::new(store.clone(), Clock::simulated(1_700_000_000_000));
        let planner = Arc::new(Planner {
            snap: self.snap,
            ladder: self.ladder,
            exits: self.exits,
            seeds: self.seeds,
            learned: self.learned,
            given: self.given,
            full: self.full,
            sessions: self.sessions,
            kept: self.kept,
            proxies: proxy_pool(),
            now: AtomicU64::new(T0),
        });
        let records = Arc::new(MemoryRecords::default());
        let intake = Intake::new(
            tasks.clone(),
            planner.clone(),
            records.clone(),
            Arc::new(crate::services::parent::files::sample::MemoryFiles::default()),
            crate::services::site_walk::sample::site_walk_service(Arc::default()),
            crate::services::search::sample::search_service(Arc::default()),
            crate::services::batch::sample::batch_service(),
        );
        let id = Uuid::from_u128(7);
        let (country, country_chosen) = self.country;
        let spec = TaskSpec {
            id,
            url: Some("https://a.example/p".into()),
            original_url: Some("https://a.example/p".into()),
            origin: Some("https://a.example".into()),
            formats: vec![Format::from_static("doc-a")],
            country,
            country_chosen,
            actions: vec![],
            selectors: std::collections::BTreeMap::new(),
            deadline_at_ms: T0 + BUDGET,
            created_at_ms: T0,
            reply_to: None,
            type_spec: nr_shared::model::TaskTypeSpec::Scrape,
            parent: None,
            traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
            max_age_ms: 0,
        };
        records.insert(&spec).await.unwrap();
        store.create_now(spec);
        let run = Run {
            pool,
            store,
            records,
            tasks,
            planner,
            intake,
            id,
        };
        run.pick(at_ms).await;
        run
    }
}

struct Run {
    pool: Arc<MemoryPoolStore>,
    store: Arc<MemoryTaskStore>,
    /// The task's row, which its end writes.
    records: Arc<MemoryRecords>,
    tasks: Tasks,
    planner: Arc<Planner>,
    intake: Intake,
    id: Uuid,
}

/// A task over `snap` on `ladder`, to a site to go to directly with no seed, picked the first time.
async fn first_pick(snap: Snapshot, ladder: Ladder) -> Run {
    let mut over = Over::site(snap, ladder);
    over.learned.site.insert(
        kind_row(light_a(), nr_shared::learning::State::New),
        judged(1.0, 0.0),
    );
    over.first_pick().await
}

impl Run {
    /// A planner picks the task at `at_ms`.
    async fn pick(&self, at_ms: u64) {
        self.planner.now.store(at_ms, Ordering::SeqCst);
        let picked = PickedTask {
            id: self.id,
            task: TaskStore::snapshot(&*self.store, self.id).await.unwrap(),
        };
        self.intake.handle(&picked).await.unwrap();
    }

    /// The task's plan: as it is live, else as its end wrote it.
    fn plan(&self) -> Plan {
        let live = self
            .store
            .inspect(|s| s.tasks.get(&self.id).and_then(|t| t.plan.clone()));
        live.or_else(|| self.records.written(self.id)?.plan)
            .expect("planned")
    }

    /// The kind of each step set, in order.
    fn steps(&self) -> Vec<ScraperKind> {
        self.plan().steps.into_iter().map(|s| s.scraper).collect()
    }

    /// The steps open in the pools, by id.
    fn open_steps(&self) -> Vec<(StepId, ScraperKind)> {
        self.plan()
            .steps
            .into_iter()
            .filter(|s| {
                self.pool
                    .state_of(&pool::steps(&s.scraper), &item_id(self.id, s.id))
                    == ItemState::Open
            })
            .map(|s| (s.id, s.scraper))
            .collect()
    }

    /// The note of step `id`.
    fn note(&self, id: StepId) -> String {
        let prefix = format!("step {id}");
        self.plan()
            .notes
            .into_iter()
            .find(|n| n.starts_with(&format!("{prefix}:")) || n.starts_with(&format!("{prefix},")))
            .expect("the step's note")
    }

    /// Whether the task is in the task pool, to be picked.
    fn offered(&self) -> bool {
        self.pool.state_of(pool::TASKS, &self.id.to_string()) == ItemState::Open
    }

    /// The scraper reports that step `step` failed for `reason`, the site's doing, having run in
    /// the state its route was set in.
    async fn fails(&self, step: StepId, reason: FailureReason, at_ms: u64) {
        let failure = Failure::new(reason, "the site would not");
        let state = self.plan().step(step).unwrap().route.state();
        self.reports(step, failure, state, at_ms).await;
    }

    /// The scraper reports that step `step` failed with `failure`, having run in `state`.
    async fn reports(&self, step: StepId, failure: Failure, state: RouteState, at_ms: u64) {
        let set = self.plan().step(step).unwrap().clone();
        let record: StepRecord = serde_json::from_value(serde_json::json!({
            "task_id": self.id, "step_id": step, "kind": set.scraper,
            "url": "https://a.example/p",
            "site": {"origin": "https://a.example", "template": null},
            "proxy_id": set.proxy.as_ref().map(|p| p.id.clone()),
            "state": state, "http_status": 403,
            "failure": failure,
            "timings": {"ttfb_ms": null, "fetch_ms": null, "total_ms": 5}, "bytes": 0,
            "session_captured": null,
        }))
        .unwrap();
        let start = TaskStore::step_start(&*self.store, self.id, step)
            .await
            .unwrap();
        self.tasks
            .step_finished(&start, &record, at_ms)
            .await
            .unwrap();
    }

    /// The task's result as Postgres holds it, once ended.
    fn result(&self) -> Option<TaskResult> {
        self.records.held(self.id)
    }

    fn status(&self) -> Option<Ended> {
        self.result().map(|r| r.status())
    }

    fn error(&self) -> String {
        self.failure().message
    }

    /// Its failure, once ended.
    fn failure(&self) -> Failure {
        let result = self.result().expect("ended");
        result.failure().expect("failed").0.clone()
    }

    /// Why it ended failed.
    fn ended(&self) -> TaskEnd {
        let result = self.result().expect("ended");
        result.failure().expect("failed").1.clone()
    }
}

/// The site actions a task whose request sent none is given.
#[tokio::test]
async fn site_actions_choose_the_kinds_and_stay_with_the_plan() {
    let mut snap = registry(&[]);
    let browser = Declaration::scraper(
        EngineClass::Heavy,
        vec![Feature::Session],
        vec![nr_testing::formats::PAGE],
        vec![DOC],
    )
    .acting(Verb::VARIANTS);
    snap.scrapers.insert(heavy_a(), browser);
    let given = SiteActions {
        id: "watch".into(),
        steps: vec![Action::Click {
            selector: "#more".into(),
            optional: true,
        }],
    };
    let mut over = Over::site(snap, ladder());
    over.given = Some(given.clone());
    let run = over.first_pick().await;
    assert_eq!(run.steps(), [heavy_a()], "light runs no click");
    let plan = run.plan();
    assert_eq!(plan.site_actions, Some(given));
    assert!(
        plan.notes
            .iter()
            .any(|n| n.starts_with("the site actions watch: the request sent no actions")),
        "{:?}",
        plan.notes
    );
}

/// A plan made says first how the task's country was chosen.
#[tokio::test]
async fn a_plan_says_first_how_the_task_country_was_chosen() {
    let mut over = Over::site(registry(&[heavy_a()]), ladder());
    over.country = (
        Country::from_static("GB"),
        CountryChoice::Url {
            place: UrlPlace::TopLevelDomain,
            written: "uk".into(),
        },
    );
    let plan = over.first_pick().await.plan();
    assert_eq!(
        plan.notes[0],
        "the country GB: the request named none, and the URL's top-level domain `uk` names \
         it, a market an exit serves"
    );
    assert!(plan.notes[1].starts_with("step 0: "), "{:?}", plan.notes);
}

/// A site never seen: one route, the ladder's foot, given the task's time.
#[tokio::test]
async fn a_site_never_seen_starts_at_the_ladders_foot_and_a_refusal_climbs_to_the_highest() {
    let (l, b) = (light_a(), heavy_b());
    let run = Over::site(registry(&[heavy_a(), b.clone()]), ladder())
        .first_pick()
        .await;
    assert_eq!(run.open_steps(), [(0, l)]);
    assert!(!run.offered(), "taken out of the task pool");
    let plan = run.plan();
    assert_eq!(plan.steps[0].timeout_ms, BUDGET);
    assert_eq!(
        plan.notes.len(),
        2,
        "the country's, the step's: {:?}",
        plan.notes
    );
    assert!(
        plan.notes[1].starts_with("step 0: a site never seen, the ladder first: light-a (new)"),
        "{:?}",
        plan.notes
    );
    assert!(plan.heard.is_empty());

    run.fails(0, FailureReason::Blocked, T0 + 1_000).await;
    assert!(run.offered(), "handed back");
    run.pick(T0 + 1_000).await;
    assert_eq!(run.open_steps(), [(1, b)]);
    assert_eq!(run.plan().heard, [0]);
    assert!(
        run.note(1).starts_with(
            "step 1: the site refused light-a (new): the highest kind above it on the ladder \
             with a free place, heavy-b (new)"
        ),
        "{}",
        run.note(1)
    );
}

/// The highest kind above the refused one has no free place.
#[tokio::test]
async fn a_refusal_goes_to_the_next_kind_down_when_the_highest_has_no_free_place() {
    let mut over = Over::site(registry(&[heavy_a(), heavy_b()]), ladder());
    over.full = vec![heavy_b()];
    let run = over.first_pick().await;
    assert_eq!(run.open_steps(), [(0, light_a())]);
    run.fails(0, FailureReason::Captcha, T0 + 1_000).await;
    run.pick(T0 + 1_000).await;
    assert_eq!(run.open_steps(), [(1, heavy_a())]);
    assert!(
        run.note(1).contains(
            "heavy-b, the highest kind above it on the ladder, has no free place; \
             the next one down that has one"
        ),
        "{}",
        run.note(1)
    );
}

/// A site never seen where light's page came not whole.
#[tokio::test]
async fn a_page_not_whole_goes_up_one_kind_on_a_site_never_seen() {
    let light_b = kind("light-b");
    let mut snap = registry(&[heavy_a()]);
    let light = Declaration::scraper(
        EngineClass::Light,
        vec![Feature::Session],
        vec![nr_testing::formats::PAGE],
        vec![DOC],
    );
    snap.scrapers.insert(light_b.clone(), light);
    let on = Ladder(vec![light_a(), light_b.clone(), heavy_a()]);
    let run = Over::site(snap, on).first_pick().await;
    assert_eq!(run.open_steps(), [(0, light_a())]);
    run.fails(0, FailureReason::NotWhole, T0 + 1_000).await;
    run.pick(T0 + 1_000).await;
    assert_eq!(run.open_steps(), [(1, light_b)]);
    assert!(
        run.note(1)
            .starts_with("step 1: a site never seen, the ladder first: light-b (new)"),
        "{}",
        run.note(1)
    );
}

/// A site seen starts one route, the best by what was learned, whatever the ladder says, once the
/// site refused light there.
#[tokio::test]
async fn a_site_seen_starts_one_route_by_what_was_learned() {
    let (a, b) = (heavy_a(), heavy_b());
    let new = nr_shared::learning::State::New;
    let mut over = Over::site(registry(&[a.clone(), b.clone()]), ladder());
    over.learned
        .site
        .insert(kind_row(light_a(), new), judged(0.0, 1.0));
    over.learned
        .site
        .insert(kind_row(b.clone(), new), whole(2.0, 3_000.0));
    let run = over.first_pick().await;
    assert_eq!(run.open_steps(), [(0, b)]);
    assert!(
        run.note(0)
            .starts_with("step 0: the least expected time, heavy-b (new)"),
        "{}",
        run.note(0)
    );

    let run = first_pick(registry(&[a, heavy_b()]), ladder()).await;
    assert_eq!(
        run.open_steps(),
        [(0, light_a())],
        "light let in once; the kinds never judged there start nothing"
    );
}

/// A site never seen starts with the lowest kind the registry's one choice gives for the ladder.
#[tokio::test]
async fn a_site_never_seen_starts_with_the_first_kind_the_shared_choice_gives() {
    let (a, b, c) = (heavy_a(), heavy_b(), kind("heavy-c"));
    let snap = registry(&[a.clone(), b.clone(), c.clone()]);
    for on in [
        Ladder(vec![c.clone()]),
        Ladder(vec![b.clone(), c.clone(), a.clone()]),
        Ladder(vec![kind("heavy-gone"), c.clone(), b.clone(), light_a()]),
    ] {
        let formats = [Format::from_static("doc-a")];
        let needs = Needs {
            formats: &formats,
            ..Needs::default()
        };
        let first = snap.serving(needs, &on)[0].clone();
        let run = Over::site(snap.clone(), on.clone()).first_pick().await;
        assert_eq!(run.steps(), [first], "{on:?}");
    }
    let run = Over::site(snap, Ladder(vec![a.clone()])).first_pick().await;
    assert_eq!(run.steps(), [a], "light-a is not listed: it serves nothing");
}

/// The highest kind on the ladder refused.
#[tokio::test]
async fn the_highest_kind_refused_through_every_exit_ends_the_task() {
    let a = heavy_a();
    let mut snap = Snapshot::default();
    let browser = Declaration::scraper(
        EngineClass::Heavy,
        vec![Feature::Proxy, Feature::Session],
        vec![nr_testing::formats::PAGE],
        vec![DOC],
    );
    snap.scrapers.insert(a.clone(), browser);
    let mut over = Over::site(snap, Ladder(vec![a.clone()]));
    over.exits = Exits::Any;
    over.seeds = vec![seed("local", ProxyKind::Local), seed("isp", ProxyKind::Isp)];
    let run = over.first_pick().await;
    let through = |id: StepId| {
        let step = run.plan().step(id).unwrap().clone();
        (step.scraper, step.proxy.map(|p| p.id))
    };
    assert_eq!(through(0), (a.clone(), Some("local".into())));
    run.fails(0, FailureReason::Blocked, T0 + 1_000).await;
    run.pick(T0 + 1_000).await;
    assert_eq!(through(1), (a, Some("isp".into())), "nothing above it");
    assert!(
        run.note(1).starts_with(
            "step 1: the site refused heavy-a (new): no kind above it on the ladder is left; \
             the same kind, through an exit none of its routes was refused through, heavy-a \
             (new) through isp"
        ),
        "{}",
        run.note(1)
    );
    run.fails(1, FailureReason::Blocked, T0 + 2_000).await;
    run.pick(T0 + 2_000).await;
    assert_eq!(run.status(), Some(Ended::Failed));
    assert_eq!(
        run.error(),
        "no route is left: the site refused heavy-a, the highest kind on the ladder serving the \
         request, through every exit it may go out through: the site would not"
    );
    assert_eq!(
        run.ended(),
        TaskEnd::Refused { scraper: heavy_a() },
        "said on the task's end"
    );
}

/// The session `key` heavy-a captured through `isp`.
fn session(key: &str) -> Arc<PooledSession> {
    Arc::new(PooledSession::new(
        SessionRef {
            storage_key: key.into(),
            scraper: heavy_a(),
            created_at_ms: 1,
            expires_at_ms: 3_600_000,
            proven: false,
        },
        kept_exit("isp", ProxyKind::Isp, Some("http://isp:1")),
    ))
}

/// A route carrying a session the site refused blames the session.
#[tokio::test]
async fn a_refused_session_gives_way_to_another_session_then_to_a_new_visitor() {
    let mut over = Over::site(registry(&[heavy_a(), heavy_b()]), ladder());
    over.sessions = vec![session("s/1"), session("s/2")];
    let run = over.first_pick().await;
    let carried = |id: StepId| {
        let step = run.plan().step(id).unwrap().clone();
        (
            step.scraper,
            step.route.session().map(|s| s.storage_key.clone()),
            step.proxy.map(|p| p.id),
        )
    };
    assert_eq!(
        carried(0),
        (light_a(), Some("s/1".into()), Some("isp".into()))
    );
    let refused = || Failure::new(FailureReason::Blocked, "refused");
    run.reports(0, refused(), RouteState::Session, T0 + 1_000)
        .await;
    run.pick(T0 + 1_000).await;
    assert_eq!(
        carried(1),
        (light_a(), Some("s/2".into()), Some("isp".into())),
        "the same kind, another session, the same exit"
    );
    run.reports(1, refused(), RouteState::Session, T0 + 2_000)
        .await;
    run.pick(T0 + 2_000).await;
    assert_eq!(run.status(), None, "the task goes on");
    assert_eq!(
        carried(2),
        (light_a(), None, None),
        "no session left: a new visitor, at the ladder's foot"
    );
}

/// A kind no exit can carry has no route, and the plan says why.
#[tokio::test]
async fn a_kind_no_exit_can_carry_has_no_route_and_none_at_all_fails_the_task() {
    let mut snap = registry(&[]);
    let browser = Declaration::scraper(
        EngineClass::Heavy,
        vec![Feature::Proxy, Feature::Session],
        vec![nr_testing::formats::PAGE],
        vec![DOC],
    );
    snap.scrapers.insert(heavy_a(), browser);
    let isp = seed("isp", ProxyKind::Isp);
    let mut over = Over::site(snap.clone(), ladder());
    over.exits = Exits::Any;
    over.seeds = vec![isp];
    let run = over.first_pick().await;
    assert_eq!(run.open_steps(), [(0, heavy_a())]);
    let plan = run.plan();
    assert_eq!(
        plan.steps[0].proxy.as_ref().map(|p| p.id.as_str()),
        Some("isp")
    );
    assert!(
        plan.notes.contains(
            &"no exit can carry light-a: it takes no proxy, and the local seed is not usable"
                .to_string()
        ),
        "{:?}",
        plan.notes
    );

    let mut over = Over::site(snap, ladder());
    over.exits = Exits::Any;
    let run = over.first_pick().await;
    assert_eq!(run.status(), Some(Ended::Failed));
    assert_eq!(
        run.error(),
        "no exit can carry the task: light-a: it takes no proxy, and the local seed is not usable; \
         heavy-a: no seed is usable, not even local"
    );
}

/// With nothing running and the task's deadline passed, no route is set.
#[tokio::test]
async fn no_route_is_set_past_the_tasks_deadline() {
    let run = first_pick(registry(&[heavy_a()]), ladder()).await;
    run.fails(0, FailureReason::Blocked, T0 + 1_000).await;
    run.pick(T0 + BUDGET).await;
    assert_eq!(run.status(), Some(Ended::Failed));
    let failure = run.failure();
    assert_eq!(
        failure.message,
        "the task's deadline passed after its last route ended: the site would not"
    );
    assert_eq!(failure.reason, FailureReason::Blocked, "the last end's");
    assert_eq!(run.ended(), TaskEnd::Deadline);

    let run = Over::site(registry(&[heavy_a()]), ladder())
        .first_pick_at(T0 + BUDGET)
        .await;
    assert_eq!(run.status(), Some(Ended::Failed));
    let failure = run.failure();
    assert_eq!(
        failure.message,
        "the task's deadline passed before it was planned"
    );
    assert_eq!(
        (failure.reason, failure.waited_on.as_deref()),
        (FailureReason::Timeout, Some(&WaitedOn::Planner))
    );
}

/// A route expected to take longer than the task has left is not added.
#[tokio::test]
async fn a_task_none_of_whose_routes_can_be_done_in_the_time_left_fails_at_once() {
    let run = first_pick_timed().await;
    run.fails(0, FailureReason::Blocked, T0 + 1_000).await;
    let left = 5_000;
    run.pick(T0 + BUDGET - left).await;
    assert_eq!(
        run.status(),
        Some(Ended::Failed),
        "not idle until its deadline"
    );
    let failure = run.failure();
    assert_eq!(
        failure.message,
        "no route can be done in the 5000 ms the task has left: the site would not"
    );
    assert_eq!(failure.reason, FailureReason::Blocked, "the last end's");
    assert_eq!(
        run.ended(),
        TaskEnd::OutOfTime,
        "not as a site refused to the end"
    );
    assert_eq!(run.plan().steps.len(), 1, "no route added");

    let mut over = Over::site(registry(&[]), ladder());
    over.learned.site.insert(
        kind_row(light_a(), nr_shared::learning::State::New),
        whole(1.0, 200_000.0),
    );
    let run = over.first_pick().await;
    assert_eq!(run.status(), Some(Ended::Failed));
    let failure = run.failure();
    assert_eq!(
        failure.message,
        "no route can be done in the 120000 ms the task has left: 1 route of light-a left out: \
         expected to take 200000 ms at the least, more than the 120000 ms the task has left"
    );
    assert_eq!(
        (failure.reason, failure.waited_on.as_deref()),
        (FailureReason::Timeout, Some(&WaitedOn::Planner))
    );
}

/// A route is given what the task has left less what it keeps back for its parse, its note saying
/// so.
#[tokio::test]
async fn a_route_is_given_what_the_task_has_left_less_its_parses_usual_time() {
    let text_a = |ms| Kept {
        format: Format::from_static("text-a"),
        ms,
    };
    let mut over = Over::site(registry(&[]), ladder());
    over.learned.site.insert(
        kind_row(light_a(), nr_shared::learning::State::New),
        whole(1.0, 4_000.0),
    );
    over.kept = Some(text_a(1_500));
    let run = over.first_pick().await;
    let step = run.plan().steps[0].clone();
    assert_eq!(
        step.timeout_ms,
        BUDGET - 1_500,
        "what the task has left less 1.5 s"
    );
    let note = run.note(0);
    assert!(
        note.ends_with(
            "; given 118500 ms: the task's 120000 ms left less 1500 ms kept for its parse \
             (text-a's usual)"
        ),
        "{note}"
    );

    let mut over = Over::site(registry(&[]), ladder());
    over.learned.site.insert(
        kind_row(light_a(), nr_shared::learning::State::New),
        whole(1.0, 119_000.0),
    );
    over.kept = Some(text_a(1_500));
    let run = over.first_pick().await;
    assert_eq!(run.status(), Some(Ended::Failed));
    assert_eq!(run.ended(), TaskEnd::OutOfTime);
    assert_eq!(
        run.failure().message,
        "no route can be done in the 118500 ms a route is given (the task's 120000 ms left \
         less 1500 ms kept for its parse, text-a's usual): 1 route of light-a left out: \
         expected to take 119000 ms at the least, more than the 118500 ms a route is given \
         (the task's 120000 ms left less 1500 ms kept for its parse, text-a's usual)"
    );

    // What it keeps back leaves no time: the same end, with nothing left out by its own time.
    let mut over = Over::site(registry(&[]), ladder());
    over.kept = Some(text_a(BUDGET));
    let run = over.first_pick().await;
    assert_eq!(run.ended(), TaskEnd::OutOfTime);
    assert_eq!(
        run.failure().message,
        "no route can be done in the 0 ms a route is given (the task's 120000 ms left less \
         120000 ms kept for its parse, text-a's usual)"
    );
}

/// While a route runs, an end or a late route brings no route that cannot be done in the time left.
#[tokio::test]
async fn a_route_that_cannot_be_done_in_the_time_left_is_not_added_beside_a_running_one() {
    let run = first_pick_timed().await;
    let at = T0 + BUDGET - 5_000;
    assert!(run.tasks.late(run.id, 0, at).await.unwrap());
    run.pick(at).await;
    assert_eq!(run.status(), None, "the task goes on");
    assert_eq!(run.open_steps(), [(0, light_a())], "heavy-a takes 6 s");
    assert_eq!(run.plan().late, Some(0));
    assert!(
        run.plan().notes.iter().any(|n| n
            == "2 routes of heavy-a left out: expected to take 6000 ms at the least, more than \
                the 5000 ms the task has left"),
        "{:?}",
        run.plan().notes
    );
}

/// light-a and heavy-a, which takes a proxy, over the local seed and an ISP's, on a site whose page
/// light got whole in 4 s and heavy-a in 6 s.
async fn first_pick_timed() -> Run {
    first_pick_timed_through(
        vec![seed("local", ProxyKind::Local), seed("isp", ProxyKind::Isp)],
        false,
    )
    .await
}

/// As [`first_pick_timed`], over `seeds`, light-a taking a proxy too when `light_proxies`.
async fn first_pick_timed_through(seeds: Vec<ProxyCandidate>, light_proxies: bool) -> Run {
    let mut snap = registry(&[]);
    if light_proxies {
        let light = Declaration::scraper(
            EngineClass::Light,
            vec![Feature::Proxy, Feature::Session],
            vec![nr_testing::formats::PAGE],
            vec![DOC],
        );
        snap.scrapers.insert(light_a(), light);
    }
    let browser = Declaration::scraper(
        EngineClass::Heavy,
        vec![Feature::Proxy, Feature::Session],
        vec![nr_testing::formats::PAGE],
        vec![DOC],
    );
    snap.scrapers.insert(heavy_a(), browser);
    let mut learned = Learned::default();
    let new = nr_shared::learning::State::New;
    // A page whole, its document whole and parsed in the same time: what a late bound reads.
    let documented = |ms: f64| {
        let mut counts = whole(1.0, ms);
        counts.add(nr_shared::learning::Counter::Documents, 1.0);
        counts.add(nr_shared::learning::Counter::DocumentMs, ms);
        counts
    };
    learned
        .site
        .insert(kind_row(light_a(), new), documented(4_000.0));
    learned
        .site
        .insert(kind_row(heavy_a(), new), documented(6_000.0));
    let mut over = Over::site(snap, ladder());
    over.exits = Exits::Any;
    over.seeds = seeds;
    over.learned = learned;
    let run = over.first_pick().await;
    let step = run.plan().steps[0].clone();
    assert_eq!(
        (step.scraper, step.late_after_ms),
        (light_a(), Some(12_000))
    );
    run
}

/// A route its scraper tells late hands the task back, and the next pick sets one route beside it.
#[tokio::test]
async fn a_late_route_brings_one_route_beside_it_once_a_task() {
    let run = first_pick_timed().await;
    let first = run.plan().steps.len();
    assert!(run.tasks.late(run.id, 0, T0 + 12_000).await.unwrap());
    assert!(run.offered(), "handed back");
    run.pick(T0 + 12_000).await;
    assert!(!run.offered());
    let plan = run.plan();
    assert_eq!(plan.late, Some(0));
    assert_eq!(plan.steps.len(), first + 1, "one route beside it");
    assert_eq!(plan.steps[first].late_after_ms, None, "never late");
    assert_eq!(plan.steps[first].exit_late_after_ms, None, "never late");
    let beside = format!(
        "step {first}, beside step 0, late: its document not whole and parsed 12000 ms after its \
         scraper took it; "
    );
    assert!(
        plan.notes.iter().any(|n| n.starts_with(&beside)),
        "{:?}",
        plan.notes
    );
    for step in 0..=first as StepId {
        assert!(!run.tasks.late(run.id, step, T0 + 13_000).await.unwrap());
    }
    assert!(!run.offered());
}

/// A route through a seed whose time to open a way is measured is late at its exit too, three times
/// that time, 2 s at least (owner, 2026-12-08); the route beside it says both bounds, its scraper
/// having told it late by the first that passed.
#[tokio::test]
async fn a_route_through_a_measured_seed_is_late_at_its_exit_too() {
    let mut slow = seed("isp", ProxyKind::Isp);
    slow.state.speed_ms = Some(900);
    let run = first_pick_timed_through(vec![slow], true).await;
    let step = run.plan().steps[0].clone();
    assert_eq!(
        (step.late_after_ms, step.exit_late_after_ms),
        (Some(12_000), Some(2_700))
    );
    assert!(run.tasks.late(run.id, 0, T0 + 3_000).await.unwrap());
    run.pick(T0 + 3_000).await;
    let beside = "step 1, beside step 0, late: its document not whole and parsed 12000 ms after \
                  its scraper took it, or its way through its exit not open 2700 ms after it was \
                  asked; ";
    assert!(
        run.plan().notes.iter().any(|n| n.starts_with(beside)),
        "{:?}",
        run.plan().notes
    );
}

/// A late route never starts another (owner, 2026-12-08: a task has one late route): the route
/// added beside it, and every route added after it, carries neither bound, though each would carry
/// both on a task with no late route.
#[tokio::test]
async fn no_route_beside_a_late_one_nor_after_it_is_ever_late() {
    let mut slow = seed("isp", ProxyKind::Isp);
    slow.state.speed_ms = Some(900);
    let run = first_pick_timed_through(vec![slow], true).await;
    assert!(run.tasks.late(run.id, 0, T0 + 3_000).await.unwrap());
    run.pick(T0 + 3_000).await;
    assert_eq!(run.open_steps(), [(0, light_a()), (1, heavy_a())]);
    run.fails(0, FailureReason::Connect, T0 + 4_000).await;
    run.pick(T0 + 4_000).await;
    run.fails(2, FailureReason::Connect, T0 + 5_000).await;
    run.pick(T0 + 5_000).await;
    let plan = run.plan();
    assert_eq!(plan.late, Some(0));
    assert_eq!(plan.steps.len(), 4, "beside it, then two in its place");
    let step = &plan.steps[0];
    assert_eq!(
        (step.late_after_ms, step.exit_late_after_ms),
        (Some(12_000), Some(2_700)),
        "the late route's own"
    );
    for step in &plan.steps[1..] {
        assert_eq!(
            (step.late_after_ms, step.exit_late_after_ms),
            (None, None),
            "step {}",
            step.id
        );
        assert!(!run.tasks.late(run.id, step.id, T0 + 6_000).await.unwrap());
    }
    assert!(!run.offered());
}

/// The site not reached through its exit (`connect`) brings a route in its place at once while
/// another runs (owner, 2026-12-08), as an end at its address does.
#[tokio::test]
async fn a_route_that_could_not_reach_the_site_brings_one_in_its_place_while_another_runs() {
    let run = first_pick_timed().await;
    assert!(run.tasks.late(run.id, 0, T0 + 12_000).await.unwrap());
    run.pick(T0 + 12_000).await;
    assert_eq!(run.open_steps(), [(0, light_a()), (1, heavy_a())]);
    run.fails(0, FailureReason::Connect, T0 + 13_000).await;
    assert!(run.offered(), "handed back");
    run.pick(T0 + 13_000).await;
    assert_eq!(run.open_steps().len(), 2, "{:?}", run.open_steps());
    assert!(
        run.note(2).starts_with("step 2, in the place of step 0: "),
        "{}",
        run.note(2)
    );
}

/// A route the site refused while another runs hands the task back.
#[tokio::test]
async fn a_route_refused_while_another_runs_is_replaced_climbing_the_ladder() {
    let run = first_pick_timed().await;
    assert!(run.tasks.late(run.id, 0, T0 + 12_000).await.unwrap());
    run.pick(T0 + 12_000).await;
    assert_eq!(run.open_steps(), [(0, light_a()), (1, heavy_a())]);
    run.fails(0, FailureReason::Blocked, T0 + 13_000).await;
    assert!(run.offered(), "handed back");
    run.pick(T0 + 13_000).await;
    assert!(!run.offered());
    assert_eq!(run.open_steps(), [(1, heavy_a()), (2, heavy_a())]);
    let plan = run.plan();
    assert_eq!(plan.heard, [0]);
    assert_eq!(
        plan.steps[2].timeout_ms,
        BUDGET - 13_000,
        "what the task has left"
    );
    assert!(
        run.note(2).starts_with(
            "step 2, in the place of step 0: the site refused light-a (new): the highest kind \
             above it on the ladder with a free place, heavy-a (new) through local"
        ),
        "{}",
        run.note(2)
    );
}

/// An end that is not at its address adds nothing while a route runs.
#[tokio::test]
async fn an_end_not_at_its_address_waits_for_what_runs_then_a_full_choice_follows() {
    let run = first_pick_timed().await;
    assert!(run.tasks.late(run.id, 0, T0 + 12_000).await.unwrap());
    run.pick(T0 + 12_000).await;
    run.fails(0, FailureReason::NotWhole, T0 + 13_000).await;
    run.pick(T0 + 13_000).await;
    assert_eq!(run.open_steps(), [(1, heavy_a())], "nothing added");
    assert_eq!(run.plan().heard, [0]);

    run.fails(1, FailureReason::Blocked, T0 + 14_000).await;
    run.pick(T0 + 14_000).await;
    assert_eq!(run.open_steps(), [(2, heavy_a())], "light left out");
    let plan = run.plan();
    assert_eq!(plan.heard, [0, 1]);
    assert_eq!(
        plan.steps[2].proxy.as_ref().map(|p| p.id.as_str()),
        Some("local"),
        "the route refused goes after the others"
    );
}

/// A late route that ended before a planner weighed it brings nothing beside it.
#[tokio::test]
async fn a_late_route_that_ended_before_it_was_weighed_brings_nothing_beside_it() {
    let run = first_pick_timed().await;
    let first = run.plan().steps.len();
    assert!(run.tasks.late(run.id, 0, T0 + 12_000).await.unwrap());
    for step in 0..first as StepId {
        run.fails(step, FailureReason::Blocked, T0 + 12_100).await;
    }
    run.pick(T0 + 12_100).await;
    let plan = run.plan();
    assert_eq!(plan.late, Some(0));
    assert_eq!(plan.heard.len(), first);
    assert!(
        plan.steps.len() > first,
        "a full choice, nothing of the task running"
    );
    assert!(
        plan.steps[first..]
            .iter()
            .all(|s| s.late_after_ms.is_none()),
        "never late: {:?}",
        plan.steps
    );
    assert!(
        !plan.notes.iter().any(|n| n.contains(", late: ")),
        "{:?}",
        plan.notes
    );
}

/// The country a task asks for is a preference.
#[test]
fn a_route_out_of_the_country_asked_says_so() {
    use crate::services::choice::sample::seed;
    use crate::services::choice::sample::sessions::{kept_exit, pooled};
    use nr_shared::model::Route;
    use nr_shared::sessions::PooledSession;

    let route = |exit: Option<Exit>, session: Option<std::sync::Arc<PooledSession>>| Chosen {
        scraper: heavy_a(),
        class: EngineClass::Heavy,
        route: session.map_or(Route::New, |s| Route::Session(s.session.clone())),
        exit,
        capture_session: false,
        late_after_ms: None,
        exit_late_after_ms: None,
        why: String::new(),
    };
    // The test seeds and bindings come out in Canada.
    let through_seed = route(Some(Exit::Seed(seed("isp-1", ProxyKind::Isp))), None);
    assert_eq!(elsewhere(&through_seed, Country::from_static("CA")), None);
    assert_eq!(
        elsewhere(&through_seed, Country::from_static("DE")).as_deref(),
        Some(
            "it goes out in CA, not in DE as the task asked: no route the task may take goes out there"
        )
    );
    let kept = kept_exit("isp-1", ProxyKind::Isp, Some("http://isp-1:1"));
    let lending = route(
        Some(Exit::Kept(kept.clone())),
        Some(pooled(heavy_a(), kept)),
    );
    assert_eq!(
        elsewhere(&lending, Country::from_static("DE")).as_deref(),
        Some(
            "it lends session k, which goes out in CA, not in DE as the task asked: no route the task may take goes out there"
        )
    );
    let mut unplaced = seed("isp-2", ProxyKind::Isp);
    unplaced.state.exit_place = None;
    assert!(
        elsewhere(
            &route(Some(Exit::Seed(unplaced)), None),
            Country::from_static("DE")
        )
        .unwrap()
        .starts_with("it goes out in a country not known, not in DE")
    );
    assert!(
        elsewhere(&route(None, None), Country::from_static("DE"))
            .unwrap()
            .starts_with("it goes out directly, not in DE")
    );
}

/// A seed down, or of a group left out on the site, takes no route.
#[tokio::test]
async fn an_exit_down_or_left_out_takes_no_route_and_none_left_fails_the_task() {
    let mut snap = Snapshot::default();
    let browser = Declaration::scraper(
        EngineClass::Heavy,
        vec![Feature::Proxy, Feature::Session],
        vec![nr_testing::formats::PAGE],
        vec![DOC],
    );
    snap.scrapers.insert(heavy_a(), browser);
    let mut down = seed("isp-1", ProxyKind::Isp);
    down.marks.down = true;
    let mut left_out = seed("isp-2", ProxyKind::Isp);
    left_out.marks.left_out = true;
    let seeds = vec![down, left_out, seed("isp-3", ProxyKind::Isp)];
    let over_seeds = |seeds: Vec<ProxyCandidate>| {
        let mut over = Over::site(snap.clone(), ladder());
        over.exits = Exits::Proxies;
        over.seeds = seeds;
        over.first_pick()
    };
    let run = over_seeds(seeds.clone()).await;
    let plan = run.plan();
    let through: Vec<&str> = plan
        .steps
        .iter()
        .filter_map(|s| s.proxy.as_ref().map(|p| p.id.as_str()))
        .collect();
    assert_eq!(through, ["isp-3"]);
    for note in [
        "no route through isp-1: it is down: its proxy itself could not be used",
        "no route through isp-2: its group s:isp-2 is left out on the site: its proxy did not open the way there",
    ] {
        assert!(plan.notes.contains(&note.to_string()), "{:?}", plan.notes);
    }

    let run = over_seeds(seeds[..2].to_vec()).await;
    assert_eq!(run.status(), Some(Ended::Failed));
    assert_eq!(
        run.error(),
        "no usable exit: no route through isp-1: it is down: its proxy itself could not be used; \
         no route through isp-2: its group s:isp-2 is left out on the site: its proxy did not open the way there"
    );
}

/// A route of `kind` going out through `exit`.
fn route(kind: ScraperKind, exit: Option<Exit>) -> Chosen {
    Chosen {
        scraper: kind,
        class: EngineClass::Light,
        route: Route::New,
        exit,
        capture_session: false,
        late_after_ms: Some(2_400),
        exit_late_after_ms: None,
        why: String::new(),
    }
}

/// A route of `kind` carrying `session` through the exit it was captured through.
fn carrying(kind: ScraperKind, session: Arc<PooledSession>) -> Chosen {
    Chosen {
        route: Route::Session(session.session.clone()),
        exit: Some(Exit::Kept(session.exit.clone())),
        ..route(kind, None)
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the exit lookup the routes are built with"
)]
fn through(c: &ProxyCandidate) -> Option<Exit> {
    Some(Exit::Seed(c.clone()))
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the exit lookup the routes are built with"
)]
fn kept(exit: ProxyRef) -> Option<Exit> {
    Some(Exit::Kept(exit))
}

/// The proxy pool over a store of its own, empty.
fn proxy_pool() -> ProxyPool {
    let clock = Clock::simulated(T0);
    ProxyPool::new(
        Arc::new(MemoryProxyStore::new(clock)),
        clock,
        ChoiceConfig::default(),
        &SiteHoldings::of(1 << 20),
    )
}

/// The site of the steps set.
const ORIGIN: &str = "https://a.example";

/// Steps set at `T0` on the site over `seeds`, each given 30 s.
fn inputs<'a>(proxies: &'a ProxyPool, seeds: &'a [ProxyCandidate]) -> Inputs<'a> {
    Inputs {
        proxies,
        origin: ORIGIN,
        seeds,
        work: &[],
        timeout_ms: 30_000,
        timed: true,
        now_ms: T0,
    }
}

#[tokio::test]
async fn a_step_goes_through_its_routes_exit_with_the_time_the_task_has_left() {
    let local = seed("local", ProxyKind::Local);
    let isp = seed("isp", ProxyKind::Isp);
    let seeds = [local.clone(), isp.clone()];
    let proxies = proxy_pool();
    let inputs = inputs(&proxies, &seeds);
    let steps = [
        step(&route(light_a(), through(&local)), 0, &inputs)
            .await
            .unwrap(),
        step(&route(heavy_a(), through(&isp)), 1, &inputs)
            .await
            .unwrap(),
        step(&route(light_a(), None), 2, &inputs).await.unwrap(),
    ];
    let laid: Vec<_> = steps
        .iter()
        .map(|s| {
            (
                s.id,
                s.scraper.clone(),
                s.proxy.as_ref().map(|x| x.id.clone()),
                s.timeout_ms,
            )
        })
        .collect();
    assert_eq!(
        laid,
        [
            (0, light_a(), Some("local".into()), 30_000),
            (1, heavy_a(), Some("isp".into()), 30_000),
            (2, light_a(), None, 30_000),
        ]
    );
    assert!(
        steps.iter().all(|s| s.late_after_ms == Some(2_400)),
        "late as chosen"
    );
    let direct = steps[0].proxy.as_ref().unwrap();
    assert_eq!(
        (direct.kind, direct.url.as_deref(), direct.token.as_ref()),
        (ProxyKind::Local, None, None),
        "local = direct"
    );
    assert_eq!(
        steps[1].proxy.as_ref().unwrap().token,
        None,
        "an isp seed through its own address"
    );
    assert_eq!(steps[0].offered_at_ms, 0, "set by the planner's write");
}

/// Every new use of a rotating seed on a site goes out through one of the site's tokens
/// (routes.md, **A site's token on a rotating seed**): the steps of two tasks on a calm site show
/// it one address; another site has its own.
#[tokio::test]
async fn the_steps_of_two_tasks_on_a_site_go_out_through_its_token() {
    let rot = seed("rot", ProxyKind::Rotating);
    let seeds = [rot.clone()];
    let proxies = proxy_pool();
    let first_task = inputs(&proxies, &seeds);
    let first = step(&route(light_a(), through(&rot)), 0, &first_task)
        .await
        .unwrap()
        .proxy
        .unwrap();
    let second_task = Inputs {
        now_ms: T0 + 5_000,
        ..inputs(&proxies, &seeds)
    };
    let second = step(&route(heavy_a(), through(&rot)), 0, &second_task)
        .await
        .unwrap()
        .proxy
        .unwrap();
    let token = first.token.clone().expect("through the site's token");
    assert_eq!(token.given_at_ms, T0);
    assert_eq!(second.token, Some(token.clone()), "the same token");
    assert_eq!(second.url, first.url, "one address");
    assert_eq!(
        first.url.as_deref(),
        Some(format!("http://u-{}:p@rot:1", token.token).as_str())
    );
    assert_eq!(
        second.expires_at_ms(),
        Some(T0 + 600_000),
        "its window runs from the token's giving"
    );
    let elsewhere = Inputs {
        origin: "https://b.example",
        ..inputs(&proxies, &seeds)
    };
    let other = step(&route(light_a(), through(&rot)), 0, &elsewhere)
        .await
        .unwrap()
        .proxy
        .unwrap();
    assert_ne!(other.token, Some(token), "another site its own");
}

/// A step the site's tokens would all end before is given one more, which the next such step takes.
#[tokio::test]
async fn a_step_the_sites_tokens_would_end_before_is_given_one_more() {
    let rot = seed("rot", ProxyKind::Rotating);
    let seeds = [rot.clone()];
    let proxies = proxy_pool();
    let first = step(
        &route(light_a(), through(&rot)),
        0,
        &inputs(&proxies, &seeds),
    )
    .await
    .unwrap()
    .proxy
    .unwrap();
    // Set 10 s before the window ends, given 30 s.
    let late = Inputs {
        now_ms: T0 + 590_000,
        ..inputs(&proxies, &seeds)
    };
    let next = step(&route(light_a(), through(&rot)), 1, &late)
        .await
        .unwrap()
        .proxy
        .unwrap();
    let next_token = next.token.clone().unwrap();
    assert_ne!(Some(next_token.clone()), first.token, "a new token");
    assert_eq!(next_token.given_at_ms, T0 + 590_000);
    assert_ne!(next.url, first.url, "another address");
    let after = step(&route(heavy_a(), through(&rot)), 2, &late)
        .await
        .unwrap()
        .proxy
        .unwrap();
    assert_eq!(after.token, Some(next_token), "the one that lasts it");
}

#[tokio::test]
async fn a_session_goes_out_through_the_exit_it_was_earned_through() {
    let captured = kept_exit(
        "rot",
        ProxyKind::Rotating,
        Some("http://u-captured:p@rot:1"),
    );
    let seeds = [seed("rot", ProxyKind::Rotating)];
    let proxies = proxy_pool();
    let step = step(
        &carrying(light_a(), pooled(heavy_a(), captured)),
        0,
        &inputs(&proxies, &seeds),
    )
    .await
    .unwrap();
    assert_eq!(
        step.route.session().map(|s| s.storage_key.as_str()),
        Some("k")
    );
    let proxy = step.proxy.as_ref().unwrap();
    assert_eq!(proxy.url.as_deref(), Some("http://u-captured:p@rot:1"));
    assert_eq!(
        proxy.token.as_ref().map(|t| t.token.as_str()),
        Some("captured"),
        "with the token it was kept through"
    );
    assert_eq!(
        proxy.expires_at_ms(),
        Some(600_000),
        "it ends with the token's window, from its giving"
    );
}

#[tokio::test]
async fn a_kept_exit_goes_out_with_its_seeds_place_as_it_is_now() {
    // Kept before the seed's place was known.
    let captured = kept_exit(
        "rot",
        ProxyKind::Rotating,
        Some("http://u-captured:p@rot:1"),
    );
    let mut rot = seed("rot", ProxyKind::Rotating);
    rot.state.seed.market = Some(Country::from_static("CA"));
    rot.state.exit_place = Some(ExitPlace {
        country: Some(Country::from_static("CA")),
        timezone: Some("America/Vancouver".into()),
        location: None,
    });
    let proxies = proxy_pool();
    let step = step(
        &route(heavy_a(), kept(captured.clone())),
        0,
        &inputs(&proxies, std::slice::from_ref(&rot)),
    )
    .await
    .unwrap();
    let proxy = step.proxy.as_ref().unwrap();
    assert_eq!(proxy.url.as_deref(), Some("http://u-captured:p@rot:1"));
    assert_eq!(proxy.token, captured.token, "its token kept");
    assert_eq!(proxy.market.as_ref().map(Country::as_str), Some("CA"));
    assert_eq!(proxy.place, rot.state.exit_place);
}

#[tokio::test]
async fn a_step_added_once_its_task_weighed_a_late_one_is_never_late() {
    let seeds = [seed("local", ProxyKind::Local)];
    let proxies = proxy_pool();
    let inputs = Inputs {
        timed: false,
        ..inputs(&proxies, &seeds)
    };
    let step = step(&route(light_a(), through(&seeds[0])), 0, &inputs)
        .await
        .unwrap();
    assert_eq!(step.late_after_ms, None);
}

/// The ideal routes, checked on simulated sites.
mod route_cases;
