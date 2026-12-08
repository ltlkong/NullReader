//! Seeds, sessions, kinds and template learning through the whole planning
//! service against a real Valkey, ignored by default:
//!
//! `NR_PLANNING_SMOKE_VALKEY=redis://valkey:6379/15 cargo test -p nr-planner -- --ignored planning::live --test-threads=1`
//!
//! Use a scratch server: it deletes every `nr:*` key, and publishes on
//! channels shared by all databases.

use nr_shared::model::Country;
use std::collections::HashMap;
use std::sync::Arc;

use nr_shared::held::budget::SiteHoldings;
use nr_shared::learning::HeldLearning;
use nr_shared::model::{
    ExitPlace, FailureReason, Plan, ProxyKind, ProxyRef, ProxySeed, ScraperKind, SessionRef,
};
use nr_shared::proxy_pool::choice::{ChoiceConfig, ProxyPool};
use nr_shared::proxy_pool::{Probe, ProxyState};
use nr_shared::registry::Directory;
use nr_shared::sessions::{HeldSessions, KnownLifetime, PooledSession};
use nr_shared::stores::{self, Heard, Stores};
use nr_shared::tasks::{self as live, PickedTask, TaskStore};
use nr_shared::templates::{self, TemplateChange, TemplateStore};
use nr_shared::time::Clock;
use nr_shared::valkey::Kv;
use nr_shared::valkey::{ValkeyTaskStore, ValkeyTemplateStore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Planned, PlanningService};
use crate::records::Records as _;
use crate::records::memory::MemoryRecords;
use crate::services::Infra;
use crate::services::choice::sample::place;
use crate::services::intake::{Intake, PlanSource};
use crate::services::live::{directory, heavy_only, ladder, scratch, spec};
use crate::services::sites::{HeldSites, Sites};
use crate::services::templates::HeldTemplates;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

/// What the holders built here are given.
const HELD: SiteHoldings = SiteHoldings::of(1 << 26);

const PUBLIC: &str = "https://plan-smoke.example";
/// The storage key of the session most tests keep for the site.
const KEY: &str = "s/plan-smoke";

async fn valkey() -> Kv {
    let url = std::env::var("NR_PLANNING_SMOKE_VALKEY").expect("NR_PLANNING_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    scratch(&kv).await;
    kv
}

/// A check of a seed in `country` (none: where `place()` is) that took `latency_ms`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a check's result, as `ProxyState::checked` takes it"
)]
fn probe(latency_ms: u64, country: Option<&str>) -> Result<Probe, String> {
    Ok(Probe {
        latency_ms,
        download: Ok(1_000),
        exit_ip: None,
        place: Some(placed(country)),
    })
}

/// The place an exit in `country` comes out at (none: `place()`'s).
fn placed(country: Option<&str>) -> ExitPlace {
    let mut at = place();
    if let Some(country) = country {
        at.country = Some(Country::parse(country).unwrap());
    }
    at
}

/// `local` (the fastest) and, with `isp`, one isp seed (`isp-0`); healthy.
async fn seeds(kv: &Kv, isp: bool) {
    let store = Stores::on(kv.clone(), Clock::Wall).proxies();
    store
        .put(&ProxyState::new(ProxySeed::local()).checked(probe(5, None), 1))
        .await
        .unwrap();
    if isp {
        isp_seed(kv, "isp-0", 50, None).await;
    }
}

/// A healthy isp seed `id` at `http://{id}.invalid:1`, in `market`.
async fn isp_seed(kv: &Kv, id: &str, latency_ms: u64, market: Option<&str>) {
    let seed = ProxySeed {
        id: id.into(),
        kind: ProxyKind::Isp,
        url: Some(format!("http://{id}.invalid:1")),
        market: market.map(|m| Country::parse(m).unwrap()),
        sticky_ms: None,
        group: None,
    };
    Stores::on(kv.clone(), Clock::Wall)
        .proxies()
        .put(&ProxyState::new(seed).checked(probe(latency_ms, market), 1))
        .await
        .unwrap();
}

/// Seed `id`'s health check: up (`Some` latency) or failed.
async fn check(kv: &Kv, id: &str, latency_ms: Option<u64>, at_ms: u64) {
    let store = Stores::on(kv.clone(), Clock::Wall).proxies();
    let seed = store.get(id).await.unwrap().unwrap();
    let market = seed.seed.market;
    let probe = match latency_ms {
        Some(ms) => probe(ms, market.as_ref().map(Country::as_str)),
        None => Err("no answer".into()),
    };
    store.put(&seed.checked(probe, at_ms)).await.unwrap();
}

fn local() -> ProxyRef {
    exit("local", ProxyKind::Local, None)
}

/// The exit of isp seed `id`, in `market`.
fn isp(id: &str, market: Option<&str>) -> ProxyRef {
    let mut exit = exit(id, ProxyKind::Isp, Some(&format!("http://{id}.invalid:1")));
    exit.market = market.map(|m| Country::parse(m).unwrap());
    exit.place = Some(placed(market));
    exit
}

/// The exit of seed `id`, where its check placed it.
fn exit(id: &str, kind: ProxyKind, url: Option<&str>) -> ProxyRef {
    ProxyRef {
        id: id.into(),
        kind,
        sticky_ms: None,
        url: url.map(str::to_string),
        market: None,
        place: Some(placed(None)),
        group: None,
        exit_ip: None,
        token: None,
    }
}

/// A session `key` of the public site that `kind` captured just now through `exit`, in the pool as
/// a kept success leaves it.
async fn session(kv: &Kv, key: &str, kind: ScraperKind, exit: ProxyRef) {
    let session = SessionRef {
        storage_key: key.into(),
        scraper: kind,
        created_at_ms: Clock::Wall.now_ms(),
        expires_at_ms: Clock::Wall.now_ms() + 600_000,
        proven: false,
    };
    Stores::on(kv.clone(), Clock::Wall)
        .sessions()
        .add(PUBLIC, &PooledSession::new(session, exit), None)
        .await
        .unwrap();
}

/// The storage keys of the public site's sessions in the pool.
async fn pooled(kv: &Kv) -> Vec<String> {
    let mut keys: Vec<String> = HeldSessions::new(
        Stores::on(kv.clone(), Clock::Wall).sessions(),
        Clock::Wall,
        &HELD,
    )
    .of(PUBLIC)
    .await
    .unwrap()
    .iter()
    .map(|s| s.storage_key().to_string())
    .collect();
    keys.sort();
    keys
}

/// A planner over the registry `directory`, its routes as chosen.
fn planner_over(kv: &Kv, directory: Directory, use_local: bool) -> PlanningService {
    let tasks = live::Tasks::new(Arc::new(ValkeyTaskStore::new(kv.clone())), Clock::Wall);
    let infra = Infra {
        sessions: Stores::on(kv.clone(), Clock::Wall).sessions(),
        directory,
        tasks,
        clock: Clock::Wall,
    };
    let cfg = ChoiceConfig {
        use_local,
        ..ChoiceConfig::default()
    };
    PlanningService::new(
        infra,
        Arc::new(crate::records::memory::MemoryRecords::default()),
        HeldTemplates::new(
            Stores::on(kv.clone(), Clock::Wall).templates(),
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
            cfg,
            &HELD,
        ),
        HeldSites::new(Sites::default()),
        &HELD,
        ladder(),
        super::FileKind::new(
            nr_shared::model::Format::from_static("site-files"),
            nr_shared::model::ScraperKind::from_static("file-reader"),
        ),
    )
}

/// Heavy only: the kind that takes a session its own kind captured.
fn planner(kv: &Kv, use_local: bool) -> PlanningService {
    planner_over(kv, heavy_only(), use_local)
}

/// Light and heavy.
fn both(kv: &Kv) -> PlanningService {
    planner_over(kv, directory(), true)
}

async fn plan_for(planner: &PlanningService, origin: &str) -> Planned {
    plan_in(planner, origin, "US").await
}

async fn plan_in(planner: &PlanningService, origin: &str, country: &str) -> Planned {
    let mut spec = spec(Clock::Wall.new_id());
    spec.url = Some(format!("{origin}/p"));
    spec.original_url = spec.url.clone();
    spec.origin = Some(origin.into());
    spec.country = Country::parse(country).unwrap();
    planner.plan(&spec, None).await.unwrap()
}

fn planned(p: Planned) -> Plan {
    match p {
        Planned::Write { plan, .. } => plan,
        Planned::Fail(f, _) => panic!("failed: {}", f.message),
        Planned::Deadline => panic!("its deadline passed"),
    }
}

/// The best route's step: (exit seed, has a session).
fn first(plan: &Plan) -> (Option<String>, bool) {
    let s = &plan.steps[0];
    (
        s.proxy.as_ref().map(|p| p.id.clone()),
        s.route.session().is_some(),
    )
}

/// The best route's step: (exit seed, the session it carries).
fn carried(plan: &Plan) -> (Option<String>, Option<String>) {
    let s = &plan.steps[0];
    (
        s.proxy.as_ref().map(|p| p.id.clone()),
        s.route.session().map(|s| s.storage_key.clone()),
    )
}

/// What the plan says of the sessions it left out.
fn left_out(plan: &Plan) -> Vec<&String> {
    plan.notes
        .iter()
        .filter(|n| n.contains("sessions were left out"))
        .collect()
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn by_default_local_comes_first_and_keeps_the_session_it_captured() {
    let kv = valkey().await;
    seeds(&kv, true).await;
    session(&kv, KEY, heavy_a(), local()).await;
    let plan = planned(plan_for(&planner(&kv, true), PUBLIC).await);
    assert_eq!(first(&plan), (Some("local".into()), true));
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn without_local_a_public_site_goes_through_a_proxy_and_without_a_local_session() {
    let kv = valkey().await;
    seeds(&kv, true).await;
    session(&kv, KEY, heavy_a(), local()).await;
    let plan = planned(plan_for(&planner(&kv, false), PUBLIC).await);
    assert_eq!(
        first(&plan),
        (Some("isp-0".into()), false),
        "never local; the session captured through local is not used"
    );
    // Nothing is said of it, and planning took nothing out of the pool.
    assert!(left_out(&plan).is_empty(), "{:?}", plan.notes);
    assert_eq!(pooled(&kv).await, [KEY]);
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn several_sessions_of_a_site_coexist_and_requests_spread_over_them() {
    let kv = valkey().await;
    seeds(&kv, true).await;
    isp_seed(&kv, "isp-1", 60, None).await;
    isp_seed(&kv, "isp-2", 70, None).await;
    for n in 0..3 {
        session(
            &kv,
            &format!("s/{n}"),
            heavy_a(),
            isp(&format!("isp-{n}"), None),
        )
        .await;
    }
    assert_eq!(pooled(&kv).await, ["s/0", "s/1", "s/2"]);
    let planner = planner(&kv, true);
    let mut given: HashMap<(Option<String>, Option<String>), usize> = HashMap::new();
    for _ in 0..12 {
        let plan = planned(plan_for(&planner, PUBLIC).await);
        *given.entry(carried(&plan)).or_default() += 1;
    }
    // Each session four times, each through the exit it was captured through.
    let mut given: Vec<_> = given.into_iter().collect();
    given.sort();
    let each = |n: usize| ((Some(format!("isp-{n}")), Some(format!("s/{n}"))), 4);
    assert_eq!(given, [each(0), each(1), each(2)]);
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn a_request_for_a_country_gets_a_session_earned_there() {
    let kv = valkey().await;
    seeds(&kv, false).await;
    isp_seed(&kv, "us-0", 50, Some("US")).await;
    isp_seed(&kv, "de-0", 60, Some("DE")).await;
    isp_seed(&kv, "fr-0", 70, Some("FR")).await;
    session(&kv, "s/us", heavy_a(), isp("us-0", Some("US"))).await;
    session(&kv, "s/de", heavy_a(), isp("de-0", Some("DE"))).await;
    let planner = planner(&kv, true);
    for _ in 0..3 {
        let plan = planned(plan_in(&planner, PUBLIC, "DE").await);
        assert_eq!(carried(&plan), (Some("de-0".into()), Some("s/de".into())));
        let plan = planned(plan_in(&planner, PUBLIC, "us").await);
        assert_eq!(carried(&plan), (Some("us-0".into()), Some("s/us".into())));
    }
    // No session was captured in FR, where a seed comes out.
    let plan = planned(plan_in(&planner, PUBLIC, "FR").await);
    assert_eq!(carried(&plan), (Some("fr-0".into()), None));
    assert!(plan.steps[0].capture_session);
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn a_session_whose_exit_seed_was_deleted_leaves_the_pool_not_by_the_planner() {
    let kv = valkey().await;
    seeds(&kv, true).await;
    session(&kv, KEY, heavy_a(), isp("isp-0", None)).await;
    Stores::on(kv.clone(), Clock::Wall)
        .proxies()
        .delete("isp-0")
        .await
        .unwrap();
    // Planned before the pool dropped it: not used, and still there.
    let planner = planner(&kv, true);
    let plan = planned(plan_for(&planner, PUBLIC).await);
    assert_eq!(first(&plan), (Some("local".into()), false));
    assert_eq!(pooled(&kv).await, [KEY], "planning deletes nothing");
    // The pool drops the sessions of a deleted seed (the worker runs it when it hears the delete).
    let gone = Stores::on(kv.clone(), Clock::Wall)
        .sessions()
        .exit_gone("isp-0")
        .await
        .unwrap();
    assert_eq!(gone, 1);
    assert!(pooled(&kv).await.is_empty());
    let plan = planned(plan_for(&planner, PUBLIC).await);
    assert_eq!(first(&plan), (Some("local".into()), false));
    assert!(left_out(&plan).is_empty(), "{:?}", plan.notes);
    scratch(&kv).await;
}

/// A session for the public site captured through `isp-0`, whose seed then failed its health check.
async fn session_through_an_unhealthy_seed(kv: &Kv) {
    seeds(kv, true).await;
    isp_seed(kv, "isp-1", 60, None).await;
    session(kv, KEY, heavy_a(), isp("isp-0", None)).await;
    check(kv, "isp-0", None, 2).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn a_session_whose_exit_cannot_be_used_now_gives_way_to_another_of_the_pool() {
    let kv = valkey().await;
    session_through_an_unhealthy_seed(&kv).await;
    session(&kv, "s/other", heavy_a(), isp("isp-1", None)).await;
    let planner = planner(&kv, false);
    for _ in 0..3 {
        let plan = planned(plan_for(&planner, PUBLIC).await);
        assert_eq!(
            carried(&plan),
            (Some("isp-1".into()), Some("s/other".into())),
            "the session whose exit is usable"
        );
        assert!(left_out(&plan).is_empty(), "{:?}", plan.notes);
    }
    assert_eq!(pooled(&kv).await, ["s/other", KEY], "both stay");
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn with_no_session_usable_now_the_plan_goes_without_and_says_why() {
    let kv = valkey().await;
    session_through_an_unhealthy_seed(&kv).await;
    let plan = planned(plan_for(&planner(&kv, false), PUBLIC).await);
    assert_eq!(
        first(&plan),
        (Some("isp-1".into()), false),
        "through another proxy, without the session"
    );
    let said = left_out(&plan);
    assert_eq!(said.len(), 1, "{:?}", plan.notes);
    assert!(
        said[0].contains(&format!("{KEY} goes out only through seed isp-0")),
        "{}",
        said[0]
    );
    // It stays in the pool, with its exit.
    let kept = HeldSessions::new(
        Stores::on(kv.clone(), Clock::Wall).sessions(),
        Clock::Wall,
        &HELD,
    )
    .of(PUBLIC)
    .await
    .unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].exit.id, "isp-0", "still with its exit");
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn a_session_left_out_is_used_again_once_its_exit_is_healthy() {
    let kv = valkey().await;
    session_through_an_unhealthy_seed(&kv).await;
    let planner = planner(&kv, false);
    let plan = planned(plan_for(&planner, PUBLIC).await);
    assert_eq!(first(&plan), (Some("isp-1".into()), false));
    check(&kv, "isp-0", Some(50), 3).await;
    let plan = planned(plan_for(&planner, PUBLIC).await);
    assert_eq!(first(&plan), (Some("isp-0".into()), true));
    assert!(left_out(&plan).is_empty(), "{:?}", plan.notes);
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn a_session_left_out_with_no_other_proxy_fails_like_any_task_without_one() {
    let kv = valkey().await;
    seeds(&kv, true).await;
    session(&kv, KEY, heavy_a(), isp("isp-0", None)).await;
    check(&kv, "isp-0", None, 2).await;
    let Planned::Fail(failure, _) = plan_for(&planner(&kv, false), PUBLIC).await else {
        panic!("planned without a usable proxy seed");
    };
    assert_eq!(failure.reason, FailureReason::Unavailable);
    assert!(
        failure.message.contains("no proxy seed is usable"),
        "{}",
        failure.message
    );
    assert_eq!(pooled(&kv).await, [KEY]);
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn a_session_past_the_sites_measured_lifetime_is_not_lent() {
    let kv = valkey().await;
    seeds(&kv, true).await;
    // Captured a quarter of an hour ago.
    let captured = Clock::Wall.now_ms() - 900_000;
    let old = SessionRef {
        storage_key: KEY.into(),
        scraper: heavy_a(),
        created_at_ms: captured,
        expires_at_ms: captured + 3_600_000,
        proven: false,
    };
    let pool = Stores::on(kv.clone(), Clock::Wall).sessions();
    pool.add(PUBLIC, &PooledSession::new(old, local()), None)
        .await
        .unwrap();
    let planner = planner(&kv, true);
    let plan = planned(plan_for(&planner, PUBLIC).await);
    assert_eq!(first(&plan), (Some("local".into()), true), "not measured");
    // The site's sessions were measured to live ten minutes.
    let known = |ms| KnownLifetime {
        ms,
        forgotten_at_ms: Clock::Wall.now_ms() + 3_600_000,
    };
    pool.set_lifetime(PUBLIC, Country::from_static("US"), Some(known(600_000)))
        .await
        .unwrap();
    let plan = planned(plan_for(&planner, PUBLIC).await);
    assert_eq!(first(&plan), (Some("local".into()), false), "too old");
    assert!(plan.steps[0].capture_session, "a fresh one is left");
    assert!(left_out(&plan).is_empty(), "{:?}", plan.notes);
    // A longer lifetime measured: lent again.
    pool.set_lifetime(PUBLIC, Country::from_static("US"), Some(known(1_800_000)))
        .await
        .unwrap();
    let plan = planned(plan_for(&planner, PUBLIC).await);
    assert_eq!(first(&plan), (Some("local".into()), true));
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn light_reuses_a_browsers_session_and_never_creates_one() {
    let kv = valkey().await;
    seeds(&kv, true).await;
    let planner = both(&kv);
    // A site never seen: light goes alone (the ladder's foot).
    let plan = planned(plan_for(&planner, PUBLIC).await);
    assert_eq!(plan.steps.len(), 1, "{:?}", plan.notes);
    let l = &plan.steps[0];
    assert_eq!(l.scraper, light_a());
    assert!(l.route.session().is_none() && !l.capture_session, "light");
    // The browser's session is in the pool.
    session(&kv, KEY, heavy_a(), isp("isp-0", None)).await;
    let plan = planned(plan_for(&planner, PUBLIC).await);
    let l = &plan.steps[0];
    assert_eq!(l.route.session().map(|s| s.storage_key.as_str()), Some(KEY));
    assert_eq!(l.proxy.as_ref().map(|p| p.id.as_str()), Some("isp-0"));
    assert!(!l.capture_session);
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn a_browser_is_not_handed_a_session_another_kind_captured() {
    let kv = valkey().await;
    seeds(&kv, true).await;
    // Captured by another browser kind than the one registered.
    session(&kv, KEY, heavy_b(), isp("isp-0", None)).await;
    // Light presents the browser that captured it, alone on a site never seen.
    let plan = planned(plan_for(&both(&kv), PUBLIC).await);
    assert_eq!(plan.steps.len(), 1, "{:?}", plan.notes);
    assert_eq!(
        plan.steps[0]
            .route
            .session()
            .map(|s| s.storage_key.as_str()),
        Some(KEY)
    );
    // The browser cannot: it goes without, and leaves one of its own.
    let plan = planned(plan_for(&planner(&kv, true), PUBLIC).await);
    let h = &plan.steps[0];
    assert_eq!(h.scraper, heavy_a());
    assert!(h.route.session().is_none() && h.capture_session);
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn without_local_and_without_a_proxy_seed_a_public_site_is_unservable() {
    let kv = valkey().await;
    seeds(&kv, false).await;
    let Planned::Fail(failure, _) = plan_for(&planner(&kv, false), PUBLIC).await else {
        panic!("planned without a proxy seed");
    };
    assert_eq!(failure.reason, FailureReason::Unavailable);
    assert!(
        failure.message.contains("proxies.use_local is false"),
        "{}",
        failure.message
    );
    scratch(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn a_private_or_internal_site_goes_out_directly_whatever_the_setting() {
    let kv = valkey().await;
    seeds(&kv, true).await;
    for origin in [
        "http://127.0.0.1:8080",
        "http://10.1.2.3",
        "http://169.254.1.1",
        "http://[::1]:8080",
        "http://nr-bench-origin:8080",
    ] {
        for use_local in [false, true] {
            let plan = planned(plan_for(&planner(&kv, use_local), origin).await);
            assert_eq!(
                first(&plan),
                (Some("local".into()), false),
                "{origin}, use_local {use_local}"
            );
            assert_eq!(plan.steps.len(), 1, "one route: heavy, directly");
        }
    }
    scratch(&kv).await;
}

/// A task through the planner's intake and the scrapers' task management.
struct Tasks {
    live: live::Tasks,
    /// What `live` is over.
    backend: Arc<ValkeyTaskStore>,
    /// The tasks' rows, in memory.
    records: Arc<MemoryRecords>,
    intake: Intake,
}

impl Tasks {
    fn new(kv: &Kv, planning: PlanningService) -> Self {
        let backend = Arc::new(ValkeyTaskStore::new(kv.clone()));
        let live = live::Tasks::new(backend.clone(), Clock::Wall);
        let records = Arc::new(MemoryRecords::default());
        Self {
            intake: Intake::new(
                live.clone(),
                Arc::new(planning),
                records.clone(),
                Arc::new(crate::services::parent::files::sample::MemoryFiles::default()),
                crate::services::site_walk::sample::site_walk_service(Arc::default()),
                crate::services::search::sample::search_service(Arc::default()),
                crate::services::batch::sample::batch_service(),
            ),
            live,
            backend,
            records,
        }
    }

    /// Create a task for `path` of the test origin and plan it.
    async fn planned(&self, path: &str) -> (Uuid, Plan) {
        let id = Clock::Wall.new_id();
        let mut spec = spec(id);
        spec.url = Some(format!("{}{path}", spec.origin.as_deref().unwrap()));
        spec.original_url = spec.url.clone();
        self.records.insert(&spec).await.unwrap();
        self.live.create(&spec, Clock::Wall.now_ms()).await.unwrap();
        let picked = PickedTask {
            id,
            task: self.backend.snapshot(id).await.unwrap(),
        };
        self.intake.handle(&picked).await.unwrap();
        let task = self.backend.task(id).await.unwrap().unwrap();
        (id, task.plan.expect("planned"))
    }
}

/// The planner's whole part in site templates, on Valkey.
#[tokio::test]
#[ignore = "needs Valkey: set NR_PLANNING_SMOKE_VALKEY"]
async fn a_template_filed_is_planned_under_and_a_restarted_planner_reads_it() {
    let kv = valkey().await;
    seeds(&kv, false).await;
    let shutdown = CancellationToken::new();
    let planning = both(&kv);
    planning.templates.follow(shutdown.clone()).await;
    // The filings, to await, heard from before the pages are filed.
    let (hear, mut heard) = stores::changes::<TemplateChange>();
    let store = ValkeyTemplateStore::new(kv.clone());
    store.follow(shutdown.clone(), hear);
    assert!(matches!(heard.recv().await, Some(Heard::Subscribed)));
    let tasks = Tasks::new(&kv, planning);

    let (_, plan) = tasks.planned("/item/12345").await;
    assert_eq!(plan.site.template, None, "nothing known of the origin");
    let origin = plan.site.origin;
    for path in ["/item/12345", "/item/23456"] {
        let url = url::Url::parse(&origin).unwrap().join(path).unwrap();
        let shape = url_templates::AddressShape::of(&url);
        let page = url_templates::Template {
            segments: shape.segments.into_iter().map(Some).collect(),
            names: shape.names,
            fingerprint: vec![1, 2, 3],
            pages: 1,
        };
        templates::file(&store, &origin, &page, Clock::Wall.now_ms())
            .await
            .unwrap();
    }
    let mut filed = Vec::new();
    while filed.len() < 2 {
        if let Heard::Change(change) = heard.recv().await.expect("the pages are filed") {
            filed.push(change.template);
        }
    }
    let template = filed.pop().expect("the second filing");
    assert_eq!(template.template.text(), "/item/{a}");

    // The planner holds it (its own write, applied).
    let (_, plan) = tasks.planned("/item/67890").await;
    assert_eq!(plan.site.template.as_ref(), Some(&template.id));
    let (_, plan) = tasks.planned("/other").await;
    assert_eq!(plan.site.template, None);

    // A planner started afterwards holds nothing: it reads Valkey.
    shutdown.cancel();
    let restarted = Tasks::new(&kv, both(&kv));
    let (_, plan) = restarted.planned("/item/777").await;
    assert_eq!(plan.site.template, Some(template.id));
    scratch(&kv).await;
}
