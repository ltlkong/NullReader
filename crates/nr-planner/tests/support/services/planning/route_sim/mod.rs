//! A simulation of the planner's routes on a made-up site, to check the route choice without a live
//! site.

use nr_shared::model::Country;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use nr_shared::held::budget::SiteHoldings;
use nr_shared::learning::{Counted, Counts, HeldLearning, Learned, Row, State};
use nr_shared::model::{
    Artifact, Blame, CountryChoice, Ended, EngineClass, Failure, FailureReason, Feature, Format,
    FormatSpec, Means, Plan, ProxyKind, ProxySeed, Route, ScraperKind, ScraperStatus, SessionRef,
    SiteKeys, Step, StepId, StepRecord, TaskId, TaskResult, TaskSpec, Timings, Verdict, WarmKey,
};
use nr_shared::pool::{self, Handled, PoolStore, Work};
use nr_shared::producer::{Assignment, Declaration};
use nr_shared::proxy_pool::choice::{ChoiceConfig, ProxyPool};
use nr_shared::proxy_pool::{Probe, ProxyState, ProxyStore};
use nr_shared::registry::{Directory, Ladder, Registration, RegistryStore, Said};
use nr_shared::sessions::{PooledSession, SessionStore};
use nr_shared::tasks::{Counters, StepStart, TaskDue, TaskSnapshot, TaskStore, Tasks};
use nr_shared::time::Clock;
use nr_testing::formats::{DOC, PICTURE};
use nr_testing::kinds::{heavy_a, heavy_b, light_a};
use nr_testing::learning::MemoryLearningStore;
use nr_testing::pool::MemoryPoolStore;
use nr_testing::proxy_pool::MemoryProxyStore;
use nr_testing::registry::MemoryRegistryStore;
use nr_testing::sessions::MemorySessionStore;
use nr_testing::tasks::{Beside, MemoryTaskStore};
use nr_testing::templates::MemoryTemplateStore;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::records::Records as _;
use crate::records::memory::MemoryRecords;
use crate::services::Infra;
use crate::services::choice::sample::{place, whole};
use crate::services::intake::Intake;
use crate::services::parent::files::sample::MemoryFiles;
use crate::services::planning::PlanningService;
use crate::services::sites::{HeldSites, Sites};
use crate::services::templates::HeldTemplates;

/// What the planner's holders are given.
const HELD: SiteHoldings = SiteHoldings::of(1 << 26);
/// When the simulation starts (unix ms).
const START_MS: u64 = 1_700_000_000_000;
/// How long a task has, from its creation to its deadline.
pub(crate) const TASK_MS: u64 = 120_000;
/// How long a user's step's captured session is kept (the scraper runtime's `SESSION_KEEP_MS`).
const SESSION_KEEP_MS: u64 = 6 * 3_600_000;
/// How long a light kind holds an origin warm after a page whole there.
const LIGHT_WARM_MS: u64 = 90_000;
/// How long a browser keeps its page parked on the site (`WARM_IDLE`).
const HEAVY_WARM_MS: u64 = 120_000;
/// What a registration lives for between beats (the registry's TTL).
const LIFE: Duration = Duration::from_secs(15);
/// What each step sends and receives through its exit.
const STEP_TRAFFIC: u64 = 100_000;
/// The country every task asks for.
const COUNTRY: Country = Country::from_static("CA");

/// L1: stands for Lightpanda's light scraper.
pub(crate) fn l1() -> ScraperKind {
    light_a()
}

/// L2: the second light scraper.
pub(crate) fn l2() -> ScraperKind {
    ScraperKind::parse("light-b").unwrap()
}

/// H1: the first heavy scraper.
pub(crate) fn h1() -> ScraperKind {
    heavy_a()
}

/// H2: the second heavy scraper.
pub(crate) fn h2() -> ScraperKind {
    heavy_b()
}

/// The time a kind takes to a page whole: L1 0.5 s, L2 0.6 s, H1 4 s, H2 6 s.
pub(crate) fn page_ms(kind: &ScraperKind) -> u64 {
    match kind.as_str() {
        "light-a" => 500,
        "light-b" => 600,
        "heavy-a" => 4_000,
        "heavy-b" => 6_000,
        other => panic!("no page time for {other}"),
    }
}

/// Which kinds are registered and on the ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SimLadder {
    /// `[L1, L2, H1]`.
    Three,
    /// `[L1, L2, H1, H2]`.
    Four,
}

/// What the kinds have learned before a case starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LearnedBefore {
    /// What a running system's kinds bring.
    OfTheMarket,
    /// Nothing learned anywhere.
    Nowhere,
}

impl std::fmt::Display for LearnedBefore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LearnedBefore::OfTheMarket => "learned on the market",
            LearnedBefore::Nowhere => "nothing learned anywhere",
        })
    }
}

/// The other sites of the market where the kinds got their pages before a case starts
/// ([`LearnedBefore::OfTheMarket`]).
const MARKET_SITES: [&str; 4] = [
    "https://market-1.example",
    "https://market-2.example",
    "https://market-3.example",
    "https://market-4.example",
];
/// The pages each kind's new visitors got whole on each of them.
const PAGES_A_SITE: f64 = 5.0;

/// How a visitor comes to the site.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Visit<'a> {
    pub scraper: &'a ScraperKind,
    /// Carrying a session, on a page or connection kept warm, or new.
    pub state: State,
    /// The session it carries (its storage key).
    pub session: Option<&'a str>,
    /// The seed it goes out through.
    pub exit: Option<&'a str>,
}

/// How the site answers a visit, and when (ms after the step was taken).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    Whole(u64),
    NotWhole(u64),
    Refused(u64),
    /// No document: a fault of the exit's on the way, for its reason.
    Fault(u64, FailureReason),
    /// No answer: the warm state the step was set on is gone, and it fails at once.
    WarmGone,
}

impl Answer {
    /// The page whole, in the kind's time.
    pub(crate) fn whole(kind: &ScraperKind) -> Answer {
        Answer::Whole(page_ms(kind))
    }

    /// The page not whole, in the kind's time.
    pub(crate) fn not_whole(kind: &ScraperKind) -> Answer {
        Answer::NotWhole(page_ms(kind))
    }

    /// Refused, in the kind's time.
    pub(crate) fn refused(kind: &ScraperKind) -> Answer {
        Answer::Refused(page_ms(kind))
    }

    /// A fault of the exit's for `reason`, in the kind's time.
    pub(crate) fn fault(kind: &ScraperKind, reason: FailureReason) -> Answer {
        assert_eq!(reason.blame(), Blame::Exit, "{reason:?} is no exit's fault");
        Answer::Fault(page_ms(kind), reason)
    }

    fn ms(self) -> u64 {
        match self {
            Answer::Whole(ms)
            | Answer::NotWhole(ms)
            | Answer::Refused(ms)
            | Answer::Fault(ms, _) => ms,
            Answer::WarmGone => 0,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Answer::Whole(_) => "whole",
            Answer::NotWhole(_) => "not whole",
            Answer::Refused(_) => "refused",
            Answer::Fault(_, reason) => reason.as_str(),
            Answer::WarmGone => "warm state gone",
        }
    }
}

/// How the site answers each visit.
pub(crate) type Site = Box<dyn Fn(&Visit<'_>) -> Answer + Send + Sync>;

/// A step a fake scraper holds.
struct Running {
    task: TaskId,
    step: StepId,
    start: StepStart,
    record: StepRecord,
    answer: Answer,
    ends_at_ms: u64,
    /// When it is told late, while it is not told yet.
    late_at_ms: Option<u64>,
    /// The warm state it keeps after a page whole, carrying no session.
    parks: Option<WarmKey>,
}

/// A fake scraper: one instance of its kind.
struct Scraper {
    scraper: ScraperKind,
    class: EngineClass,
    declaration: Declaration,
    capacity: u32,
    running: Vec<Running>,
    /// What it holds warm, until when, by origin and exit: light's connections, a browser's page
    /// parked.
    warm: HashMap<(String, Option<String>), (WarmKey, u64)>,
}

impl Scraper {
    fn instance(&self) -> String {
        format!("{}-1", self.scraper)
    }

    /// The warm states it holds now, as its status says them.
    fn warm(&self, now: u64) -> Vec<WarmKey> {
        let mut keys: Vec<WarmKey> = self
            .warm
            .values()
            .filter(|(_, until)| *until > now)
            .map(|(key, _)| key.clone())
            .collect();
        keys.sort_by(|a, b| {
            let exit = |k: &WarmKey| k.exit.as_ref().map(|e| e.id.clone());
            (&a.origin, exit(a)).cmp(&(&b.origin, exit(b)))
        });
        keys
    }

    fn registration(&self, now: u64) -> Registration {
        Registration::Scraper {
            instance: self.instance(),
            scraper: self.scraper.clone(),
            declaration: self.declaration.clone(),
            status: ScraperStatus {
                warm: self.warm(now),
                active: self.running.len() as u32,
                capacity: self.capacity,
            },
        }
    }
}

/// What a step of a task came to.
#[derive(Debug, Clone)]
struct Taken {
    claimed_ms: u64,
    end: String,
}

/// A route of a task as it ran.
#[derive(Debug, Clone)]
pub(crate) struct RouteSeen {
    pub step: StepId,
    pub scraper: ScraperKind,
    /// As the planner chose it (its note): new, session or warm.
    pub state: String,
    /// The session it carried (its storage key).
    pub session: Option<String>,
    /// The seed it went out through.
    pub exit: Option<String>,
    /// Whole, not whole, refused, cancelled, or not taken.
    pub end: String,
    /// Set beside a late route.
    pub beside: bool,
    /// When it was set and taken, ms after the task was created.
    pub set_ms: u64,
    pub taken_ms: Option<u64>,
    /// Why the planner chose it.
    pub note: String,
}

/// A task as it ran.
#[derive(Debug, Clone)]
pub(crate) struct TaskRun {
    pub id: TaskId,
    pub routes: Vec<RouteSeen>,
    pub status: Option<Ended>,
    /// Why it failed.
    pub error: Option<String>,
    /// The most routes of it that ran at once.
    pub most_at_once: usize,
    /// The plan's notes that name no step.
    pub other_notes: Vec<String>,
}

impl TaskRun {
    /// Each route as `kind state end` (the session it carried after its state, as `session(key)`).
    pub(crate) fn routes(&self) -> Vec<String> {
        self.routes
            .iter()
            .map(|r| {
                let state = match &r.session {
                    Some(key) => format!("{}({key})", r.state),
                    None => r.state.clone(),
                };
                format!("{} {state} {}", r.scraper, r.end)
            })
            .collect()
    }

    /// Whether only one route ran at a time, but a late route beside one.
    pub(crate) fn one_at_a_time(&self) -> bool {
        let beside = self.routes.iter().any(|r| r.beside);
        self.most_at_once <= 1 || (beside && self.most_at_once <= 2)
    }

    /// The whole run, said for the report.
    pub(crate) fn said(&self, case: &str) -> String {
        let mut out = format!("== {case}, task {}\n", self.id.as_u128());
        for r in &self.routes {
            let taken = r
                .taken_ms
                .map_or("never taken".to_string(), |ms| format!("taken at {ms} ms"));
            let _ = writeln!(
                out,
                "  step {}: {} {}{} via {} -> {} (set at {} ms, {taken}){}\n    why: {}",
                r.step,
                r.scraper,
                r.state,
                r.session
                    .as_ref()
                    .map_or(String::new(), |k| format!(" carrying {k}")),
                r.exit.as_deref().unwrap_or("direct"),
                r.end,
                r.set_ms,
                if r.beside {
                    ", beside a late route"
                } else {
                    ""
                },
                r.note,
            );
        }
        for note in &self.other_notes {
            let _ = writeln!(out, "  note: {note}");
        }
        let _ = writeln!(
            out,
            "  ended: {:?}{}; most routes at once: {}",
            self.status,
            self.error
                .as_ref()
                .map_or(String::new(), |e| format!(", because {e}")),
            self.most_at_once
        );
        out
    }
}

/// The planner, the stores, the fake scrapers and the site.
pub(crate) struct Sim {
    clock: Clock,
    pool: Arc<MemoryPoolStore>,
    backend: Arc<MemoryTaskStore>,
    /// The stores the task writes reach beside it.
    beside: Beside,
    /// The tasks' rows: written as a task is made, and as it ends; where a stored page is found.
    rows: Arc<MemoryRecords>,
    /// The worker's storage, where a stored page's files are, or are gone.
    files: Arc<MemoryFiles>,
    registry: Arc<MemoryRegistryStore>,
    tasks: Tasks,
    intake: Intake,
    learning_view: HeldLearning,
    scrapers: Vec<Scraper>,
    site: Site,
    /// The origins of the tasks that hold a kind's places, and how long their steps run (their page
    /// whole then).
    holding: HashMap<String, u64>,
    taken: HashMap<(TaskId, StepId), Taken>,
    most_at_once: HashMap<TaskId, usize>,
    next_id: u128,
    captured: u64,
    shutdown: CancellationToken,
}

impl Drop for Sim {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

impl Sim {
    /// The ladder's kinds, each with four places, on its ladder, over two healthy seeds, knowing
    /// what the learned rows say and nothing of the site, no session, answering as `site` says.
    pub(crate) async fn new(ladder: SimLadder, before: LearnedBefore, site: Site) -> Sim {
        let clock = Clock::simulated(START_MS);
        let pool = Arc::new(MemoryPoolStore::default());
        let learning = Arc::new(MemoryLearningStore::default());
        let proxies = Arc::new(MemoryProxyStore::new(clock));
        let sessions = Arc::new(MemorySessionStore::default());
        let beside = Beside {
            learning: learning.clone(),
            proxies: proxies.clone(),
            sessions: sessions.clone(),
        };
        let backend = Arc::new(MemoryTaskStore::writing(pool.clone(), beside.clone()));
        let registry = Arc::new(MemoryRegistryStore::default());
        let shutdown = CancellationToken::new();
        let directory = Directory::start(registry.clone(), shutdown.clone()).await;
        let tasks = Tasks::new(backend.clone(), clock);

        for (id, kind, url, speed) in [
            ("local", ProxyKind::Local, None, 5),
            ("isp-1", ProxyKind::Isp, Some("http://isp-1.invalid:1"), 50),
        ] {
            let seed = ProxySeed {
                id: id.into(),
                kind,
                url: url.map(str::to_string),
                market: None,
                sticky_ms: None,
                group: None,
            };
            // Both at one speed: an exit's pace leaves the routes' times as the rows say them.
            let probe = Probe {
                latency_ms: speed,
                download: Ok(1_000),
                exit_ip: None,
                place: Some(place()),
            };
            let state = ProxyState::new(seed).checked(Ok(probe), START_MS);
            proxies.put(&state).await.unwrap();
        }

        let kinds = match ladder {
            SimLadder::Three => vec![l1(), l2(), h1()],
            SimLadder::Four => vec![l1(), l2(), h1(), h2()],
        };
        let scrapers = kinds
            .iter()
            .map(|kind| {
                let class = if kind.as_str().starts_with("light") {
                    EngineClass::Light
                } else {
                    EngineClass::Heavy
                };
                let outputs = match class {
                    EngineClass::Http | EngineClass::Light => vec![DOC],
                    EngineClass::Heavy => vec![DOC, PICTURE],
                };
                Scraper {
                    scraper: kind.clone(),
                    class,
                    declaration: Declaration::scraper(
                        class,
                        vec![Feature::Proxy, Feature::Session],
                        vec![nr_testing::formats::PAGE],
                        outputs,
                    ),
                    capacity: 4,
                    running: Vec::new(),
                    warm: HashMap::new(),
                }
            })
            .collect();

        let infra = Infra {
            sessions: sessions.clone(),
            directory,
            tasks: tasks.clone(),
            clock,
        };
        let rows = Arc::new(MemoryRecords::default());
        let files = Arc::new(MemoryFiles::default());
        let planning = PlanningService::new(
            infra,
            rows.clone(),
            HeldTemplates::new(
                Arc::new(MemoryTemplateStore::default()),
                clock,
                HELD.learned,
            ),
            HeldLearning::new(learning.clone(), clock, HELD.learned),
            ProxyPool::new(proxies.clone(), clock, ChoiceConfig::default(), &HELD),
            HeldSites::new(Sites::default()),
            &HELD,
            Ladder(kinds.clone()),
            crate::services::planning::FileKind::new(
                nr_shared::model::Format::from_static("site-files"),
                nr_shared::model::ScraperKind::from_static("file-reader"),
            ),
        );
        let intake = Intake::new(
            tasks.clone(),
            Arc::new(planning),
            rows.clone(),
            files.clone(),
            crate::services::site_walk::sample::site_walk_service(Arc::default()),
            crate::services::search::sample::search_service(Arc::default()),
            crate::services::batch::sample::batch_service(),
        );
        let sim = Sim {
            clock,
            pool,
            backend,
            beside,
            rows,
            files,
            registry,
            tasks,
            intake,
            learning_view: HeldLearning::new(learning, clock, HELD.learned),
            scrapers,
            site,
            holding: HashMap::new(),
            taken: HashMap::new(),
            most_at_once: HashMap::new(),
            next_id: 0,
            captured: 0,
            shutdown,
        };
        if before == LearnedBefore::OfTheMarket {
            for origin in MARKET_SITES {
                let rows = kinds
                    .iter()
                    .map(|kind| {
                        let row = Row::Kind {
                            scraper: kind.clone(),
                            state: State::New,
                        };
                        (row, whole(PAGES_A_SITE, page_ms(kind) as f64))
                    })
                    .collect();
                sim.learn(origin, rows);
            }
        }
        sim.beat().await;
        sim
    }

    /// The time now (unix ms).
    pub(crate) fn now(&self) -> u64 {
        self.clock.now_ms()
    }

    /// `kind` has `places` places from now on.
    pub(crate) fn places(&mut self, kind: &ScraperKind, places: u32) {
        self.scraper(kind).capacity = places;
    }

    fn scraper(&mut self, kind: &ScraperKind) -> &mut Scraper {
        self.scrapers
            .iter_mut()
            .find(|s| s.scraper == *kind)
            .expect("a kind of the ladder")
    }

    /// What was learned of `origin`, as the planner reads it now.
    pub(crate) async fn learned(&self, origin: &str) -> Learned {
        let site = SiteKeys {
            origin: origin.into(),
            template: None,
        };
        self.learning_view
            .learned(Some(COUNTRY), &site)
            .await
            .unwrap()
    }

    /// The learned rows hold `rows` on `origin`, counted now.
    pub(crate) fn learn(&self, origin: &str, rows: Vec<(Row, Counts)>) {
        let counted = Counted {
            country: Some(COUNTRY),
            site: SiteKeys {
                origin: origin.into(),
                template: None,
            },
            vendor: None,
            rows,
        };
        self.beside.learning.count(&counted, self.now());
    }

    /// The pool holds a session of `kind`'s on `origin`, captured now through `local` and kept 6
    /// hours.
    pub(crate) async fn session(
        &self,
        origin: &str,
        storage_key: &str,
        kind: &ScraperKind,
        proven: bool,
    ) {
        let now = self.now();
        let exit = nr_shared::model::ProxyRef {
            id: "local".into(),
            kind: ProxyKind::Local,
            url: None,
            market: None,
            sticky_ms: None,
            place: Some(place()),
            group: None,
            exit_ip: None,
            token: None,
        };
        let session = SessionRef {
            storage_key: storage_key.into(),
            scraper: kind.clone(),
            created_at_ms: now,
            expires_at_ms: now + SESSION_KEEP_MS,
            proven,
        };
        self.beside
            .sessions
            .add(origin, &PooledSession::new(session, exit), None)
            .await
            .unwrap();
    }

    /// Task `id` as its end wrote it, else as task management holds it.
    pub(crate) async fn snapshot(&self, id: TaskId) -> TaskSnapshot {
        match self.rows.written(id) {
            Some(written) => written,
            None => self.backend.snapshot(id).await.unwrap().unwrap(),
        }
    }

    /// The storage keys of the sessions the pool holds for `origin`.
    pub(crate) async fn sessions(&self, origin: &str) -> Vec<String> {
        let read = self.beside.sessions.read(origin).await.unwrap();
        read.sessions
            .iter()
            .map(|p| p.storage_key().to_string())
            .collect()
    }

    /// Another task, on `origin`, holds every place of `kind` with a step that runs `ms`, and a
    /// second step of it waits in the pool.
    pub(crate) async fn hold_places(&mut self, kind: &ScraperKind, origin: &str, ms: u64) {
        let capacity = self.scraper(kind).capacity as usize;
        let now = self.now();
        let spec = self.spec(origin, vec![DOC.format]);
        self.make(&spec).await;
        let class = self.scraper(kind).class;
        let steps: Vec<Step> = (0..=capacity as StepId)
            .map(|id| Step {
                sheets: false,
                id,
                scraper: kind.clone(),
                class,
                proxy: None,
                route: nr_shared::model::Route::New,
                capture_session: false,
                timeout_ms: TASK_MS,
                late_after_ms: None,
                exit_late_after_ms: None,
                offered_at_ms: now,
                work: Assignment {
                    own: vec![DOC.format],
                    conversions: Vec::new(),
                },
            })
            .collect();
        let plan = Plan {
            site: SiteKeys {
                origin: origin.into(),
                template: None,
            },
            steps,
            heard: Vec::new(),
            late: None,
            planned_at_ms: now,
            notes: vec!["holds the places".into()],
            site_actions: None,
        };
        self.tasks
            .planned(&spec, &plan, 0, Counters::default(), now)
            .await
            .unwrap();
        self.holding.insert(origin.to_string(), ms);
        self.claim().await;
    }

    /// Task `spec` made as the planner makes it: its row, then the task in the task pool.
    async fn make(&self, spec: &TaskSpec) {
        self.rows.insert(spec).await.unwrap();
        self.backend.create_now(spec.clone());
    }

    fn spec(&mut self, origin: &str, formats: Vec<Format>) -> TaskSpec {
        self.next_id += 1;
        let now = self.now();
        TaskSpec {
            id: Uuid::from_u128(self.next_id),
            url: Some(format!("{origin}/p")),
            original_url: Some(format!("{origin}/p")),
            origin: Some(origin.into()),
            formats,
            country: COUNTRY,
            country_chosen: CountryChoice::Named,
            actions: Vec::new(),
            selectors: std::collections::BTreeMap::new(),
            deadline_at_ms: now + TASK_MS,
            created_at_ms: now,
            reply_to: None,
            type_spec: nr_shared::model::TaskTypeSpec::Scrape,
            parent: None,
            traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
            max_age_ms: 0,
        }
    }

    /// A task for the page of `origin` in `formats`, run until it ends.
    pub(crate) async fn task(&mut self, origin: &str, formats: &[FormatSpec]) -> TaskRun {
        self.task_taking(origin, formats, 0).await
    }

    /// A task for the page of `origin` in `formats` that takes a page stored up to `max_age_ms`
    /// ago, run until it ends.
    pub(crate) async fn task_taking(
        &mut self,
        origin: &str,
        formats: &[FormatSpec],
        max_age_ms: u64,
    ) -> TaskRun {
        let spec = TaskSpec {
            max_age_ms,
            ..self.spec(origin, formats.iter().map(|f| f.format.clone()).collect())
        };
        let id = spec.id;
        self.make(&spec).await;
        loop {
            self.round().await;
            if self.result(id).is_some() {
                break;
            }
            // Up to the deadline, then on to what a step still running reports after it.
            let next = match self.next_at() {
                Some(at) if self.now() >= spec.deadline_at_ms => at,
                Some(at) => at.min(spec.deadline_at_ms),
                None => spec.deadline_at_ms,
            };
            self.advance_to(next).await;
            if self.now() >= spec.deadline_at_ms && self.result(id).is_none() {
                let due = TaskDue::Deadline { task: id };
                self.tasks.run_due(&due, self.now()).await.unwrap();
            }
            self.events().await;
        }
        self.run_of(&spec)
    }

    /// The worker's storage.
    pub(crate) fn files(&self) -> &MemoryFiles {
        &self.files
    }

    /// Task `id` as its end wrote it to its row, and the result the row holds, once it ended.
    pub(crate) fn ended(&self, id: TaskId) -> Option<(TaskSnapshot, TaskResult)> {
        Some((self.rows.written(id)?, self.rows.held(id)?))
    }

    /// Let `ms` go by, all that happens meanwhile happening.
    pub(crate) async fn idle(&mut self, ms: u64) {
        let until = self.now() + ms;
        loop {
            self.round().await;
            let Some(at) = self.next_at().filter(|at| *at <= until) else {
                self.advance_to(until).await;
                self.round().await;
                return;
            };
            self.advance_to(at).await;
            self.events().await;
        }
    }

    /// Plan what the task pool holds, then let the scrapers take what their pools hold, until
    /// neither has anything to do.
    async fn round(&mut self) {
        loop {
            self.beat().await;
            let planned = self.plan().await;
            self.beat().await;
            let taken = self.claim().await;
            if !planned && !taken {
                return;
            }
        }
    }

    /// Every scraper says its status (its warm states, its places taken).
    async fn beat(&self) {
        let now = self.now();
        for scraper in &self.scrapers {
            let registration = scraper.registration(now);
            let said = Said::Up {
                registration: registration.clone(),
            };
            self.registry
                .beat(&registration, LIFE, &said)
                .await
                .unwrap();
        }
    }

    /// The planner picks and plans each task in the task pool.
    async fn plan(&self) -> bool {
        let mut any = false;
        loop {
            let now = self.now();
            let claimed = self.backend.claim_tasks(1, now).await.unwrap();
            let Some(claimed) = claimed.into_iter().next() else {
                return any;
            };
            any = true;
            let handled = match &claimed.work {
                Work::Read(picked) => self.intake.handle(picked).await.unwrap(),
                Work::Gone | Work::Unread(_) => Handled::Done,
            };
            if matches!(handled, Handled::Done) {
                self.pool.complete(pool::TASKS, &claimed.id).await.unwrap();
            }
        }
    }

    /// Each scraper takes what its pool holds while it has a free place, the warm steps set for it
    /// first.
    async fn claim(&mut self) -> bool {
        let now = self.now();
        let mut any = false;
        for at in 0..self.scrapers.len() {
            let (kind, free, prefer) = {
                let s = &self.scrapers[at];
                let free = (s.capacity as usize).saturating_sub(s.running.len());
                (s.scraper.clone(), free, vec![s.instance()])
            };
            if free == 0 {
                continue;
            }
            let claimed = self
                .backend
                .claim_steps(&pool::steps(&kind), &prefer, free, now)
                .await
                .unwrap();
            for claimed in claimed {
                let (task, step) = claimed
                    .id
                    .rsplit_once(':')
                    .map(|(t, s)| (t.parse::<TaskId>().unwrap(), s.parse::<StepId>().unwrap()))
                    .expect("a step's item names its task and step");
                let start = self.backend.step_start(task, step).await.unwrap();
                let running = self.take(at, task, step, start, now);
                self.taken.insert(
                    (task, step),
                    Taken {
                        claimed_ms: now,
                        end: "running".into(),
                    },
                );
                self.scrapers[at].running.push(running);
                let at_once = self
                    .scrapers
                    .iter()
                    .flat_map(|s| &s.running)
                    .filter(|r| r.task == task)
                    .count();
                let most = self.most_at_once.entry(task).or_default();
                *most = (*most).max(at_once);
                any = true;
            }
        }
        any
    }

    /// Scraper `at` takes step `step` of `task`: how the site answers it, and what it reports.
    fn take(
        &mut self,
        at: usize,
        task: TaskId,
        step: StepId,
        start: StepStart,
        now: u64,
    ) -> Running {
        let spec = start.spec.clone().expect("a live task");
        let plan = start.plan.clone().expect("a planned task");
        let set = plan.step(step).expect("the step is in the plan").clone();
        let exit = set.proxy.as_ref().map(|p| p.id.clone());
        let scraper = &mut self.scrapers[at];
        let class = scraper.class;
        // Light keeps its connections to the origin through the exit.
        let warm_id = (spec.origin.clone().unwrap(), exit.clone());
        let on_warm = matches!(set.route, Route::Warm { .. });
        let held = scraper
            .warm
            .get(&warm_id)
            .is_some_and(|(_, until)| *until > now);
        if on_warm && held && class == EngineClass::Heavy {
            scraper.warm.remove(&warm_id);
        }
        let gone = on_warm && !held;
        let state = if gone { State::New } else { set.route.state() };
        let visit = Visit {
            scraper: &set.scraper,
            state,
            session: set.route.session().map(|s| s.storage_key.as_str()),
            exit: exit.as_deref(),
        };
        let answer = match self.holding.get(spec.origin.as_deref().unwrap()) {
            _ if gone => Answer::WarmGone,
            Some(ms) => Answer::Whole(*ms),
            None => (self.site)(&visit),
        };
        let ends_at_ms = now + answer.ms();
        let captured = matches!(answer, Answer::Whole(_))
            && set.capture_session
            && class == EngineClass::Heavy;
        let session_captured = captured.then(|| {
            self.captured += 1;
            SessionRef {
                storage_key: format!("s/{}/{}", set.scraper, self.captured),
                scraper: set.scraper.clone(),
                created_at_ms: ends_at_ms,
                expires_at_ms: ends_at_ms + SESSION_KEEP_MS,
                proven: false,
            }
        });
        let record = record(&spec, &plan, &set, answer, state, now, session_captured);
        // What it keeps warm after a page whole: never what carried a session (its cookies are the
        // session's).
        let parks = set.route.session().is_none().then(|| WarmKey {
            origin: spec.origin.clone().unwrap(),
            exit: set.proxy.clone(),
        });
        Running {
            task,
            step,
            start,
            record,
            answer,
            ends_at_ms,
            late_at_ms: set
                .late_after_ms
                .map(|late| now + late)
                .filter(|late| *late < ends_at_ms),
            parks,
        }
    }

    /// When the next thing happens: an answer comes, or a step is late.
    fn next_at(&self) -> Option<u64> {
        self.scrapers
            .iter()
            .flat_map(|s| &s.running)
            .flat_map(|r| [Some(r.ends_at_ms), r.late_at_ms])
            .flatten()
            .min()
    }

    async fn advance_to(&self, at: u64) {
        let now = self.now();
        if at > now {
            tokio::time::advance(Duration::from_millis(at - now)).await;
        }
    }

    /// What is due now happens: steps late are told so, answers that came are reported, and the
    /// steps cancelled stop.
    async fn events(&mut self) {
        let now = self.now();
        for at in 0..self.scrapers.len() {
            let late: Vec<(TaskId, StepId)> = self.scrapers[at]
                .running
                .iter_mut()
                .filter(|r| r.late_at_ms.is_some_and(|late| late <= now))
                .map(|r| {
                    r.late_at_ms = None;
                    (r.task, r.step)
                })
                .collect();
            for (task, step) in late {
                self.tasks.late(task, step, now).await.unwrap();
            }
        }
        loop {
            let due = self
                .scrapers
                .iter()
                .enumerate()
                .flat_map(|(at, s)| s.running.iter().enumerate().map(move |(i, r)| (at, i, r)))
                .filter(|(_, _, r)| r.ends_at_ms <= now)
                .min_by_key(|(_, _, r)| r.ends_at_ms)
                .map(|(at, i, _)| (at, i));
            let Some((at, i)) = due else {
                break;
            };
            let running = self.scrapers[at].running.remove(i);
            self.tasks
                .step_finished(&running.start, &running.record, now)
                .await
                .unwrap();
            if let Some(taken) = self.taken.get_mut(&(running.task, running.step)) {
                taken.end = running.answer.word().into();
            }
            if matches!(running.answer, Answer::Whole(_))
                && let Some(key) = running.parks.clone()
            {
                let scraper = &mut self.scrapers[at];
                let hold = match scraper.class {
                    EngineClass::Http | EngineClass::Light => LIGHT_WARM_MS,
                    EngineClass::Heavy => HEAVY_WARM_MS,
                };
                let id = (key.origin.clone(), key.exit.as_ref().map(|e| e.id.clone()));
                scraper.warm.insert(id, (key, now + hold));
            }
            self.stop_cancelled();
        }
    }

    /// The steps cancelled (their task won or ended) stop at once.
    fn stop_cancelled(&mut self) {
        let cancels = self.backend.inspect(|s| s.cancels.clone());
        for scraper in &mut self.scrapers {
            scraper.running.retain(|r| {
                let cancelled = cancels
                    .iter()
                    .any(|c| c.task_id == r.task && c.step_id == r.step);
                if cancelled && let Some(taken) = self.taken.get_mut(&(r.task, r.step)) {
                    taken.end = "cancelled".into();
                }
                !cancelled
            });
        }
    }

    /// How task `id` ended, once the planner ended it and Postgres holds it.
    fn result(&self, id: TaskId) -> Option<Ended> {
        self.rows.held(id).map(|r| r.status())
    }

    fn run_of(&self, spec: &TaskSpec) -> TaskRun {
        let result = self.rows.held(spec.id);
        let plan = self.rows.written(spec.id).and_then(|t| t.plan);
        let plan = plan.unwrap_or_else(|| Plan {
            site: SiteKeys {
                origin: spec.origin.clone().unwrap(),
                template: None,
            },
            steps: Vec::new(),
            heard: Vec::new(),
            late: None,
            planned_at_ms: 0,
            notes: Vec::new(),
            site_actions: None,
        });
        let note_of = |id: StepId| {
            plan.notes
                .iter()
                .find(|n| {
                    n.starts_with(&format!("step {id}:")) || n.starts_with(&format!("step {id},"))
                })
                .cloned()
                .unwrap_or_default()
        };
        let routes = plan
            .steps
            .iter()
            .map(|step| {
                let note = note_of(step.id);
                let taken = self.taken.get(&(spec.id, step.id));
                RouteSeen {
                    step: step.id,
                    scraper: step.scraper.clone(),
                    state: state_in(&note, &step.scraper),
                    session: step.route.session().map(|s| s.storage_key.clone()),
                    exit: step.proxy.as_ref().map(|p| p.id.clone()),
                    end: taken.map_or("not taken".into(), |t| t.end.clone()),
                    beside: note.contains(", beside step "),
                    set_ms: step.offered_at_ms - spec.created_at_ms,
                    taken_ms: taken.map(|t| t.claimed_ms - spec.created_at_ms),
                    note,
                }
            })
            .collect();
        let other_notes = plan
            .notes
            .iter()
            .filter(|n| !n.starts_with("step "))
            .cloned()
            .collect();
        TaskRun {
            id: spec.id,
            routes,
            status: result.as_ref().map(TaskResult::status),
            error: result
                .as_ref()
                .and_then(|r| r.failure().map(|(e, _)| e.message.clone())),
            most_at_once: self.most_at_once.get(&spec.id).copied().unwrap_or(0),
            other_notes,
        }
    }
}

/// The state the note of a step says its route is in.
fn state_in(note: &str, kind: &ScraperKind) -> String {
    let named = format!("{kind} (");
    note.rmatch_indices(&named)
        .next()
        .and_then(|(at, _)| {
            let rest = &note[at + named.len()..];
            rest.split_once(')').map(|(state, _)| state.to_string())
        })
        .unwrap_or_else(|| "?".into())
}

/// What a scraper reports of step `set` of the task.
fn record(
    spec: &TaskSpec,
    plan: &Plan,
    set: &Step,
    answer: Answer,
    state: State,
    claimed_ms: u64,
    session_captured: Option<SessionRef>,
) -> StepRecord {
    let ms = answer.ms();
    let (verdict, failure, status) = match answer {
        Answer::Whole(_) => (Some(Verdict::whole()), None, Some(200)),
        Answer::WarmGone => (
            None,
            Some(Failure::new(
                FailureReason::NoParkedPage,
                "no warm state is kept on the origin through its exit",
            )),
            None,
        ),
        Answer::NotWhole(_) => (
            Some(Verdict {
                means: Some(Means::Incomplete),
                rule: Some("sim-incomplete".into()),
                vendor: None,
                check: None,
            }),
            Some(Failure::new(
                FailureReason::NotWhole,
                "the page is not whole",
            )),
            Some(200),
        ),
        Answer::Refused(_) => {
            // A refusal of a session that got pages before is the session's.
            let proven = set.route.session().is_some_and(|s| s.proven);
            let reason = if proven {
                FailureReason::SessionExpired
            } else {
                FailureReason::Blocked
            };
            (
                Some(Verdict {
                    means: Some(Means::Challenged),
                    rule: Some("sim-check".into()),
                    vendor: None,
                    check: None,
                }),
                Some(Failure::new(
                    reason,
                    "the site's check turned the visitor away",
                )),
                Some(403),
            )
        }
        Answer::Fault(_, reason) => (
            None,
            Some(Failure::new(
                reason,
                "the exit failed on the way to the site",
            )),
            None,
        ),
    };
    let whole = matches!(answer, Answer::Whole(_));
    let came = !matches!(answer, Answer::Fault(..));
    let artifacts = if whole {
        spec.formats
            .iter()
            .map(|format| Artifact {
                format: format.clone(),
                storage_key: format!("a/{}/{}/{format}", spec.id, set.id),
                size: 1_000,
                content_type: "text/html".into(),
            })
            .collect()
    } else {
        Vec::new()
    };
    StepRecord {
        notes: Vec::new(),
        task_id: spec.id,
        step_id: set.id,
        scraper: set.scraper.clone(),
        instance: format!("{}-1", set.scraper),
        claimed_at_ms: claimed_ms,
        url: spec.url.clone().unwrap(),
        site: plan.site.clone(),
        proxy_id: set.proxy.as_ref().map(|p| p.id.clone()),
        site_token: set
            .proxy
            .as_ref()
            .and_then(|p| p.token.as_ref())
            .map(|t| t.token.clone()),
        state,
        identity: None,
        http_status: status,
        verdict,
        page_opened: whole,
        passed_check: None,
        stopped_on: None,
        failure,
        late: None,
        timings: Timings {
            ttfb_ms: came.then_some(ms),
            commit_ms: came.then_some(ms),
            document_ms: came.then_some(ms),
            ready_ms: whole.then_some(ms),
            fetch_ms: came.then_some(ms),
            total_ms: ms,
            ..Timings::default()
        },
        bytes: 50_000,
        traffic_bytes: STEP_TRAFFIC,
        artifacts,
        document: None,
        session_captured,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
        loops: Vec::new(),
        served_from: None,
    }
}
