//! What one plain light task costs in Valkey round trips, service by
//! service, against a real Valkey (scripts and pipelines need the server),
//! ignored by default:
//!
//! `NR_ROUND_TRIPS_VALKEY=redis://valkey:6379/15 cargo test -p nr-planner -- --ignored services::live:: --nocapture`
//!
//! Use a scratch database: it deletes every `nr:*` key. The task goes
//! through create, plan, scraper claim and finish, and end, with 23 seeds in
//! the pool. Round trips per part are asserted as a budget, for a warm and a
//! first plan of a site. A second test covers what the session pool adds.

use crate::services::sites::Sites;
use nr_shared::model::Country;
use std::sync::Arc;

use async_trait::async_trait;
use nr_shared::held::budget::SiteHoldings;
use nr_shared::learning::HeldLearning;
use nr_shared::model::{
    Artifact, CountryChoice, EngineClass, Feature, Format, FormatSpec, ProxyKind, ProxySeed,
    ScrapeJob, SiteKeys, StepRecord, TaskSpec, Timings, Verdict,
};
use nr_shared::pool::{self, Handled, Work};
use nr_shared::producer::Declaration;
use nr_shared::proxy_pool::choice::{ChoiceConfig, ProxyPool};
use nr_shared::proxy_pool::{Probe, ProxyState};
use nr_shared::registry::{Directory, Ladder, Snapshot};
use nr_shared::stores::{BusError, Hear, Stores};
use nr_shared::tasks::{TaskStore, Tasks};
use nr_shared::templates::{OriginTemplates, StoredTemplate, TemplateChange, TemplateStore};
use nr_shared::time::Clock;
use nr_shared::valkey::{Counts, Kv, Traffic};
use nr_shared::valkey::{ValkeyTaskStore, ValkeyTemplateStore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::Infra;
use super::intake::Intake;
use super::planning::PlanningService;
use super::templates::HeldTemplates;
use crate::records::Records;
use crate::records::memory::MemoryRecords;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

/// The work a claim read.
trait Read<W> {
    fn read(self) -> W;
}

impl<W> Read<W> for Work<W> {
    fn read(self) -> W {
        match self {
            Work::Read(work) => work,
            Work::Gone => panic!("its owner is gone"),
            Work::Unread(why) => panic!("it does not read: {why}"),
        }
    }
}

/// What the holders built here are given.
const HELD: SiteHoldings = SiteHoldings::of(1 << 26);

const ORIGIN: &str = "https://rt.example";
const DOC: FormatSpec = FormatSpec::new("doc-a", "html", "text/html; charset=utf-8", true);

pub(crate) async fn scratch(kv: &Kv) {
    kv.clear_matching("nr:*").await;
}

/// `local` and 22 fixed seeds, healthy, each where its check placed it.
async fn seeds(kv: &Kv) {
    let store = Stores::on(kv.clone(), Clock::Wall).proxies();
    let probe = |ms| {
        Ok::<_, String>(Probe {
            latency_ms: ms,
            download: Ok(1_000),
            exit_ip: None,
            place: Some(super::choice::sample::place()),
        })
    };
    store
        .put(&ProxyState::new(ProxySeed::local()).checked(probe(5), 1))
        .await
        .unwrap();
    for n in 0..22 {
        let seed = ProxySeed {
            id: format!("isp-{n}"),
            kind: ProxyKind::Isp,
            url: Some(format!("http://isp-{n}.invalid:1")),
            market: None,
            sticky_ms: None,
            group: None,
        };
        store
            .put(&ProxyState::new(seed).checked(probe(10 + n), 1))
            .await
            .unwrap();
    }
}

/// A registry of `light-a` and `heavy-a`.
pub(crate) fn directory() -> Directory {
    directory_of(&[
        (light_a(), EngineClass::Light),
        (heavy_a(), EngineClass::Heavy),
    ])
}

/// A registry of `heavy-a` alone.
pub(crate) fn heavy_only() -> Directory {
    directory_of(&[(heavy_a(), EngineClass::Heavy)])
}

/// The ladder the live tests plan on: every kind they register, the lightest first.
pub(crate) fn ladder() -> Ladder {
    Ladder(vec![light_a(), heavy_a(), heavy_b()])
}

/// A registry of `kinds`, each routing through proxies, taking sessions and with a free place.
fn directory_of(kinds: &[(nr_shared::model::ScraperKind, EngineClass)]) -> Directory {
    let mut snap = Snapshot::default();
    for (kind, class) in kinds {
        snap.scrapers.insert(
            kind.clone(),
            Declaration::scraper(
                *class,
                vec![Feature::Proxy, Feature::Session],
                vec![nr_testing::formats::PAGE],
                vec![DOC],
            ),
        );
        snap.free.insert(kind.clone(), 1);
    }
    Directory::fixed(snap)
}

/// The template store with a plan's reads on one connection and the rest on another.
struct ReadsCounted {
    reads: ValkeyTemplateStore,
    rest: ValkeyTemplateStore,
}

#[async_trait]
impl TemplateStore for ReadsCounted {
    async fn read(&self, origin: &str) -> Result<OriginTemplates, BusError> {
        self.reads.read(origin).await
    }

    async fn write(
        &self,
        origin: &str,
        version: u64,
        template: &StoredTemplate,
    ) -> Result<bool, BusError> {
        self.rest.write(origin, version, template).await
    }

    fn follow(&self, shutdown: CancellationToken, hear: Hear<TemplateChange>) {
        self.rest.follow(shutdown, hear);
    }
}

pub(crate) fn spec(id: Uuid) -> TaskSpec {
    TaskSpec {
        id,
        url: Some(format!("{ORIGIN}/p")),
        original_url: Some(format!("{ORIGIN}/p")),
        origin: Some(ORIGIN.into()),
        formats: vec![DOC.format],
        country: Country::from_static("US"),
        country_chosen: CountryChoice::Default,
        actions: vec![],
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: Clock::Wall.now_ms() + 30_000,
        created_at_ms: Clock::Wall.now_ms(),
        reply_to: Some("planner-1".into()),
        type_spec: nr_shared::model::TaskTypeSpec::Scrape,
        parent: None,
        traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
        max_age_ms: 0,
    }
}

pub(crate) fn won(job: &ScrapeJob) -> StepRecord {
    StepRecord {
        notes: Vec::new(),
        task_id: job.task_id,
        step_id: job.step_id,
        scraper: light_a(),
        instance: "light-1".into(),
        claimed_at_ms: Clock::Wall.now_ms(),
        url: job.url.clone(),
        site: SiteKeys {
            origin: ORIGIN.into(),
            template: None,
        },
        proxy_id: job.proxy.as_ref().map(|p| p.id.clone()),
        site_token: job
            .proxy
            .as_ref()
            .and_then(|p| p.token.as_ref())
            .map(|t| t.token.clone()),
        state: nr_shared::model::RouteState::New,
        identity: None,
        http_status: Some(200),
        verdict: Some(Verdict {
            means: None,
            rule: None,
            vendor: None,
            check: None,
        }),
        failure: None,
        late: None,
        timings: Timings {
            total_ms: 5,
            ..Timings::default()
        },
        bytes: 1_000,
        traffic_bytes: 0,
        page_opened: false,
        passed_check: None,
        stopped_on: None,
        artifacts: vec![Artifact {
            format: DOC.format,
            storage_key: format!("a/20260101/{}/{}/doc-a.html", job.task_id, job.step_id),
            size: 1_000,
            content_type: DOC.content_type.into(),
        }],
        document: None,
        session_captured: None,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
        loops: Vec::new(),
        served_from: None,
    }
}

struct Meter {
    traffic: Arc<Traffic>,
    last: Counts,
    rows: Vec<(&'static str, Counts)>,
}

impl Meter {
    fn mark(&mut self, part: &'static str) {
        let now = self.traffic.counts();
        self.rows.push((part, now - self.last));
        self.last = now;
    }

    fn print(&self) {
        let mut total = Counts::default();
        println!(
            "{:<34} {:>8} {:>8} {:>6}",
            "part", "commands", "requests", "rounds"
        );
        for (part, c) in &self.rows {
            println!(
                "{part:<34} {:>8} {:>8} {:>6}",
                c.commands, c.requests, c.rounds
            );
            total.commands += c.commands;
            total.requests += c.requests;
            total.rounds += c.rounds;
        }
        println!(
            "{:<34} {:>8} {:>8} {:>6}",
            "total", total.commands, total.requests, total.rounds
        );
    }
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_ROUND_TRIPS_VALKEY"]
async fn a_plain_light_task() {
    let url = std::env::var("NR_ROUND_TRIPS_VALKEY").expect("NR_ROUND_TRIPS_VALKEY");
    let base = Kv::connect(&url).await.unwrap();
    scratch(&base).await;
    seeds(&base).await;
    let shutdown = CancellationToken::new();
    // A first task loads the scripts on the server, as a running stack has.
    one_task(&services(&base, &shutdown, directory()).await).await;
    // Fresh services: the first plan for the site reads what the planner holds.
    let services = services(&base, &shutdown, directory()).await;
    let first = one_task(&services).await;
    println!("the first task for the site:");
    first.print();
    let meter = one_task(&services).await;
    println!("the next one:");
    meter.print();
    shutdown.cancel();
    scratch(&base).await;

    // The first plan for a site reads what the planner then holds of it.
    let first_plan = first.rows.iter().find(|(part, _)| *part == "planner plan");
    assert_eq!(first_plan.map(|(_, c)| c.rounds), Some(FIRST_PLAN));

    // The round-trip budget per part of a plain plan (no session, no warm page); adding one fails
    // here.
    let rounds: Vec<(&str, usize)> = meter.rows.iter().map(|(p, c)| (*p, c.rounds)).collect();
    assert_eq!(
        rounds,
        [
            ("planner create", 1),
            ("planner claim", 1),
            ("planner plan", 2),
            ("scraper claim", 1),
            ("scraper step finished", 2),
            ("planner claim of the win", 1),
            ("planner end", 2),
        ]
    );
}

/// Every service's side, on one counted connection; the planner follows what it holds until
/// `shutdown`.
struct Services {
    traffic: Arc<Traffic>,
    tasks: Tasks,
    /// What `tasks` is over.
    backend: Arc<dyn TaskStore>,
    /// The tasks' rows, in memory: Postgres costs Valkey nothing.
    records: Arc<MemoryRecords>,
    intake: Intake,
}

/// Round trips of the first plan for a site by a planner that holds nothing of it yet.
const FIRST_PLAN: usize = 3;

/// The site's allowance of a seed a second (`proxies.site_limit`).
const TASKS_A_SECOND: u64 = 1_000;

/// The services, the planner over the registry `directory`.
async fn services(base: &Kv, shutdown: &CancellationToken, directory: Directory) -> Services {
    let (kv, traffic) = base.counted();
    let backend: Arc<dyn TaskStore> = Arc::new(ValkeyTaskStore::new(kv.clone()));
    let tasks = Tasks::new(backend.clone(), Clock::Wall);
    let infra = Infra {
        sessions: Stores::on(kv.clone(), Clock::Wall).sessions(),
        directory,
        tasks: tasks.clone(),
        clock: Clock::Wall,
    };
    let planning = PlanningService::new(
        infra,
        Arc::new(crate::records::memory::MemoryRecords::default()),
        HeldTemplates::new(
            Arc::new(ReadsCounted {
                reads: ValkeyTemplateStore::new(kv.clone()),
                rest: ValkeyTemplateStore::new(base.clone()),
            }),
            Clock::Wall,
            1 << 24,
        ),
        HeldLearning::new(
            Stores::on(kv.clone(), Clock::Wall).learning(),
            Clock::Wall,
            HELD.learned,
        ),
        ProxyPool::new(
            Stores::on(kv.clone(), Clock::Wall).proxies(),
            Clock::Wall,
            ChoiceConfig {
                site_limit: TASKS_A_SECOND,
                ..ChoiceConfig::default()
            },
            &HELD,
        ),
        crate::services::sites::HeldSites::new(Sites::default()),
        &HELD,
        ladder(),
        crate::services::planning::FileKind::new(
            nr_shared::model::Format::from_static("site-files"),
            nr_shared::model::ScraperKind::from_static("file-reader"),
        ),
    );
    planning.follow(shutdown.clone()).await;
    let records = Arc::new(MemoryRecords::default());
    Services {
        intake: Intake::new(
            tasks.clone(),
            Arc::new(planning),
            records.clone(),
            Arc::new(crate::services::parent::files::sample::MemoryFiles::default()),
            crate::services::site_walk::sample::site_walk_service(Arc::default()),
            crate::services::search::sample::search_service(Arc::default()),
            crate::services::batch::sample::batch_service(),
        ),
        traffic,
        tasks,
        backend,
        records,
    }
}

/// The planner makes task `spec`: its row, then the task.
async fn create(s: &Services, spec: &TaskSpec) {
    s.records.insert(spec).await.unwrap();
    s.tasks.create(spec, Clock::Wall.now_ms()).await.unwrap();
}

/// The planner picks the task handed back by its winning step, and ends it.
async fn end_won(s: &Services, id: Uuid) {
    let picked = s
        .backend
        .claim_tasks(4, Clock::Wall.now_ms())
        .await
        .unwrap();
    assert_eq!(picked.len(), 1);
    let task = picked[0].work.clone().read();
    assert_eq!(task.id, id);
    assert_eq!(s.intake.handle(&task).await.unwrap(), Handled::Removed);
}

/// One task through every service.
async fn one_task(s: &Services) -> Meter {
    let Services {
        traffic,
        tasks,
        backend,
        records,
        intake,
    } = s;
    let mut meter = Meter {
        last: traffic.counts(),
        traffic: traffic.clone(),
        rows: Vec::new(),
    };

    // Planner: its row (in memory), then the live hash, the offer to the task pool and the
    // deadline, in one script.
    let id = Clock::Wall.new_id();
    let spec = spec(id);
    create(s, &spec).await;
    meter.mark("planner create");

    // Planner: its picker claims, reading the task with the claim.
    let picked = backend.claim_tasks(4, Clock::Wall.now_ms()).await.unwrap();
    assert_eq!(picked.len(), 1);
    meter.mark("planner claim");
    let task = picked[0].work.clone().read();
    assert_eq!(intake.handle(&task).await.unwrap(), Handled::Removed);
    meter.mark("planner plan");

    // Light scraper: the claim reads the step's task (spec and plan) and its cancel marker.
    let steps = pool::steps(&light_a());
    let picked = backend
        .claim_steps(&steps, &[], 4, Clock::Wall.now_ms())
        .await
        .unwrap();
    assert_eq!(picked.len(), 1);
    let step = picked[0].work.clone().read();
    let job = step.job;
    let context = step.start.context(job.task_id, job.step_id).unwrap();
    assert_eq!(context.formats, vec![Format::from_static("doc-a")]);
    meter.mark("scraper claim");

    // The report takes the step's item out of its pool and hands the task back.
    let handled = tasks
        .step_finished(&step.start, &won(&job), Clock::Wall.now_ms())
        .await
        .unwrap();
    assert_eq!(handled, Handled::Removed);
    meter.mark("scraper step finished");

    // Planner: the claim, read whole.
    let picked = backend.claim_tasks(4, Clock::Wall.now_ms()).await.unwrap();
    assert_eq!(picked.len(), 1);
    let task = picked[0].work.clone().read();
    assert_eq!(task.id, id);
    meter.mark("planner claim of the win");
    assert_eq!(intake.handle(&task).await.unwrap(), Handled::Removed);
    meter.mark("planner end");
    let held = records.held(id).expect("the task's end is written");
    assert_eq!(held.status(), nr_shared::model::Ended::Success);
    assert!(
        tasks.snapshot(id).await.unwrap().is_none(),
        "stored and wiped"
    );
    meter
}

/// The planner's and the reporting scraper's round trips for one task of a site whose only route is
/// the browser:, and the step as it was planned.
async fn browser_task(s: &Services, captures: Option<&str>) -> ((usize, usize), ScrapeJob) {
    let Services {
        traffic,
        tasks,
        backend,
        intake,
        ..
    } = s;
    let id = Clock::Wall.new_id();
    create(s, &spec(id)).await;
    let picked = backend.claim_tasks(4, Clock::Wall.now_ms()).await.unwrap();
    let before = traffic.counts();
    intake.handle(&picked[0].work.clone().read()).await.unwrap();
    let plan = (traffic.counts() - before).rounds;

    let steps = pool::steps(&heavy_a());
    let picked = backend
        .claim_steps(&steps, &[], 4, Clock::Wall.now_ms())
        .await
        .unwrap();
    let step = picked[0].work.clone().read();
    let job = step.job;
    let mut record = won(&job);
    record.scraper = heavy_a();
    record.state = job.route.state();
    record.session_captured = captures.map(|key| nr_shared::model::SessionRef {
        storage_key: key.into(),
        scraper: heavy_a(),
        created_at_ms: Clock::Wall.now_ms(),
        expires_at_ms: Clock::Wall.now_ms() + 600_000,
        proven: false,
    });
    let before = traffic.counts();
    tasks
        .step_finished(&step.start, &record, Clock::Wall.now_ms())
        .await
        .unwrap();
    let finish = (traffic.counts() - before).rounds;
    end_won(s, id).await;
    ((plan, finish), job)
}

/// The session pool costs a task no round trip.
#[tokio::test]
#[ignore = "needs Valkey: set NR_ROUND_TRIPS_VALKEY"]
async fn a_task_that_leaves_a_session_and_the_tasks_that_carry_it() {
    let url = std::env::var("NR_ROUND_TRIPS_VALKEY").expect("NR_ROUND_TRIPS_VALKEY");
    let base = Kv::connect(&url).await.unwrap();
    scratch(&base).await;
    seeds(&base).await;
    let shutdown = CancellationToken::new();
    let services = services(&base, &shutdown, heavy_only()).await;
    // The first loads the scripts and what the planner holds of the site.
    browser_task(&services, None).await;

    // No session in the pool: the browser's step is to leave one, and does.
    let (rounds, job) = browser_task(&services, Some("s/rt")).await;
    assert!(job.route.session().is_none() && job.capture_session);
    assert_eq!(rounds, (2, 2), "a task that leaves a session");

    // The session is picked from memory, with its exit: nothing more is read for it.
    let (rounds, job) = browser_task(&services, None).await;
    assert_eq!(
        job.route.session().map(|s| s.storage_key.as_str()),
        Some("s/rt")
    );
    assert!(!job.capture_session);
    assert_eq!(rounds, (2, 2), "the first task that carries it");
    // The next: the session goes first again, and the site's sessions are held as their writes
    // publish them.
    let (rounds, job) = browser_task(&services, None).await;
    let session = job
        .route
        .session()
        .cloned()
        .expect("the session is carried");
    assert!(session.proven, "heard, not read");
    assert_eq!(rounds, (2, 2), "and the next");
    shutdown.cancel();
    scratch(&base).await;
}
