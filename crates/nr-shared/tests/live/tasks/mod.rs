//! Task management against a real Valkey.

#![expect(
    clippy::disallowed_methods,
    reason = "a live test of the store clears and reads its keys in Valkey itself"
)]

use std::sync::Arc;

use async_trait::async_trait;
use redis::AsyncCommands;
use tokio::sync::{Mutex, MutexGuard};

use super::items::sample::{first_routes, spec};
use super::scenarios::{self, Rig, report, scenario_tests, step_finished};
use super::*;
use crate::held::budget::SiteHoldings;
use crate::model::StepId;
use crate::pool::PoolStore;
use crate::proxy_pool::{ExitAddress, Limits, TokenTake};
use crate::stores::Stores;
use crate::time::Clock;
use crate::valkey::{Kv, ValkeySessionStore, keys};

/// What the holders built here are given.
const HELD: SiteHoldings = SiteHoldings::of(1 << 26);

/// The proxy pool's limits, as by default.
const LIMITS: Limits = Limits {
    site: 2,
    running: 8,
};

/// The rotating seed `rot`'s take of a token on `origin` for a use needed until `needs`, avoiding
/// `avoid`.
fn take<'a>(origin: &'a str, needs: u64, avoid: &'a [ExitAddress]) -> TokenTake<'a> {
    TokenTake {
        origin,
        seed: "rot",
        window_ms: 600_000,
        needs_until_ms: needs,
        limits: LIMITS,
        avoid,
    }
}

static SCRATCH: Mutex<()> = Mutex::const_new(());

struct ValkeyRig {
    kv: Kv,
    tasks: Tasks,
    _one_at_a_time: MutexGuard<'static, ()>,
}

async fn valkey_rig() -> ValkeyRig {
    let guard = SCRATCH.lock().await;
    let url = std::env::var("NR_PROGRESS_SMOKE_VALKEY").expect("NR_PROGRESS_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    clean(&kv).await;
    ValkeyRig {
        tasks: Stores::on(kv.clone(), Clock::Wall).tasks(),
        kv,
        _one_at_a_time: guard,
    }
}

/// The session pool on `kv`.
fn on_valkey(kv: Kv) -> crate::sessions::HeldSessions {
    crate::sessions::HeldSessions::new(Arc::new(ValkeySessionStore::new(kv)), Clock::Wall, &HELD)
}

async fn clean(kv: &Kv) {
    let mut conn = kv.conn();
    let stale: Vec<String> = redis::cmd("KEYS")
        .arg("nr:*")
        .query_async(&mut conn)
        .await
        .unwrap();
    if !stale.is_empty() {
        let _: () = conn.del(&stale).await.unwrap();
    }
}

#[async_trait]
impl Rig for ValkeyRig {
    fn tasks(&self) -> &Tasks {
        &self.tasks
    }

    fn pool(&self) -> Arc<dyn PoolStore> {
        self.tasks.backend.pool()
    }

    async fn create(&self, spec: &TaskSpec) {
        self.tasks.create(spec, spec.created_at_ms).await.unwrap();
    }

    async fn snapshot(&self, id: TaskId) -> Option<TaskSnapshot> {
        self.tasks.snapshot(id).await.unwrap()
    }

    async fn cancelled(&self, id: TaskId) -> Vec<StepId> {
        let raw: Vec<String> = self
            .kv
            .conn()
            .smembers(keys::task_cancel(id))
            .await
            .unwrap();
        let mut steps: Vec<StepId> = raw.iter().map(|s| s.parse().unwrap()).collect();
        steps.sort_unstable();
        steps
    }

    async fn timetable(&self) -> Vec<(TaskDue, u64)> {
        let raw: Vec<(String, f64)> = self
            .kv
            .conn()
            .zrange_withscores(keys::timetable(TIMETABLE), 0, -1)
            .await
            .unwrap();
        raw.into_iter()
            .map(|(member, at)| (serde_json::from_str(&member).unwrap(), at as u64))
            .collect()
    }

    async fn sync(&self) -> Vec<(SyncDue, u64)> {
        let raw: Vec<(String, f64)> = self
            .kv
            .conn()
            .zrange_withscores(keys::timetable(SYNC_TIMETABLE), 0, -1)
            .await
            .unwrap();
        raw.into_iter()
            .map(|(member, at)| (serde_json::from_str(&member).unwrap(), at as u64))
            .collect()
    }

    /// As the proxy pool's read of the seeds' usage reads it, the seed's own address.
    async fn running(&self, seed: &str, now_ms: u64) -> u64 {
        use crate::proxy_pool::ProxyStore;
        let mut of = crate::model::ProxySeed::local();
        of.id = seed.into();
        crate::valkey::ValkeyProxyStore::new(self.kv.clone())
            .usage(&[&of], "tpl_1", LIMITS, now_ms)
            .await
            .unwrap()[0]
            .running
    }

    /// Leave the scratch database empty (a scenario that panicked is cleaned up by the next one's
    /// start).
    async fn done(&self) {
        clean(&self.kv).await;
    }
}

scenario_tests!(valkey_rig, #[ignore = "needs Valkey: set NR_PROGRESS_SMOKE_VALKEY"]);

/// A session `key` a browser captured, whose bundle is kept ten more minutes.
fn captured(key: &str) -> crate::model::SessionRef {
    crate::model::SessionRef {
        storage_key: key.into(),
        scraper: crate::model::made_up_kinds::heavy_a(),
        created_at_ms: 1_500,
        expires_at_ms: crate::time::Clock::Wall.now_ms() + 600_000,
        proven: false,
    }
}

/// The storage keys of the sessions stored under `origin`, sorted.
async fn stored_under(kv: &Kv, origin: &str) -> Vec<String> {
    let mut keys: Vec<String> = kv.conn().hkeys(keys::sessions(origin)).await.unwrap();
    keys.sort();
    keys
}

/// A step that left its session dead drops it from the pool in the write that records its failure,
/// and no other session.
#[tokio::test]
#[ignore = "needs Valkey: set NR_PROGRESS_SMOKE_VALKEY"]
async fn a_dead_session_leaves_the_pool_with_the_failure() {
    use crate::held::Follow;
    use crate::model::{Failure, FailureReason};
    use crate::sessions::{PooledSession, SessionStore};
    use crate::stores::{self, Heard};

    let r = valkey_rig().await;
    let spec = spec(scenarios::DEADLINE);
    r.create(&spec).await;
    // Its steps carry the session `k`.
    let plan = first_routes();
    let shutdown = tokio_util::sync::CancellationToken::new();
    let (hear, mut said) = stores::changes();
    ValkeySessionStore::new(r.kv.clone()).follow(shutdown.clone(), hear);
    assert!(matches!(said.recv().await, Some(Heard::Subscribed)));
    // A holder of the site's sessions, kept by what the writes publish.
    let (counted, traffic) = r.kv.counted();
    let holder = on_valkey(counted);
    holder.read().await.unwrap();
    assert!(holder.of(&plan.site.origin).await.unwrap().is_empty());

    let pool = ValkeySessionStore::new(r.kv.clone());
    for key in ["k", "another"] {
        pool.add(
            &plan.site.origin,
            &PooledSession::new(captured(key), isp_proxy()),
            None,
        )
        .await
        .unwrap();
    }
    r.tasks
        .planned(&spec, &plan, 0, Counters::default(), 1_000)
        .await
        .unwrap();
    let refused = Failure::new(FailureReason::SessionExpired, "turned away");
    step_finished(&r, &report(&spec, 0, Some(refused)), 2_000).await;
    assert_eq!(
        stored_under(&r.kv, &plan.site.origin).await,
        ["another"],
        "the dead session is gone, the other stays"
    );
    // Two sessions added and the dead one removed: the holder heard each, and reads nothing.
    let read = traffic.counts();
    for _ in 0..3 {
        match said.recv().await.unwrap() {
            Heard::Change(change) => holder.apply(change),
            other => panic!("not a change of the pool: {other:?}"),
        }
    }
    let held = holder.of(&plan.site.origin).await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].storage_key(), "another");
    assert_eq!(
        traffic.counts() - read,
        crate::valkey::Counts::default(),
        "held"
    );
    shutdown.cancel();
    r.done().await;
}

/// A step's end that drops a site's token drops it alone, in the write that records the end: the
/// site's other tokens stay (routes.md, **A site's token on a rotating seed**).
#[tokio::test]
#[ignore = "needs Valkey: set NR_PROGRESS_SMOKE_VALKEY"]
async fn a_refusal_drops_the_sites_token_it_went_out_with_and_no_other() {
    use std::collections::HashSet;

    use crate::model::{Failure, FailureReason};
    use crate::proxy_pool::ProxyStore;

    let r = valkey_rig().await;
    let spec = spec(scenarios::DEADLINE);
    r.create(&spec).await;
    let plan = first_routes();
    let origin = plan.site.origin.clone();
    let proxies = crate::valkey::ValkeyProxyStore::new(r.kv.clone());
    let now = Clock::Wall.now_ms();
    let given = proxies
        .take_token(&take(&origin, now + 30_000, &[]), now)
        .await
        .unwrap();
    let given_through = ExitAddress::through("rot", &given.token);
    let other = proxies
        .take_token(
            &take(&origin, now + 30_000, std::slice::from_ref(&given_through)),
            now,
        )
        .await
        .unwrap();
    let other_through = ExitAddress::through("rot", &other.token);
    r.tasks
        .planned(&spec, &plan, 0, Counters::default(), 1_000)
        .await
        .unwrap();
    // Step 0 went out with a token no longer the site's: the site's stay.
    let mut stale = report(
        &spec,
        0,
        Some(Failure::new(FailureReason::Blocked, "turned away")),
    );
    stale.proxy_id = Some("rot".into());
    stale.site_token = Some("ended".into());
    step_finished(&r, &stale, 2_000).await;
    assert_eq!(
        proxies.site_tokens(&origin).await.unwrap().0,
        HashSet::from([given_through, other_through.clone()]),
    );
    // Step 1 went out with the token given first: dropped with its end, the other stays.
    let mut refused = report(
        &spec,
        1,
        Some(Failure::new(FailureReason::RateLimited, "too many")),
    );
    refused.proxy_id = Some("rot".into());
    refused.site_token = Some(given.token.clone());
    step_finished(&r, &refused, 2_100).await;
    assert_eq!(
        proxies.site_tokens(&origin).await.unwrap().0,
        HashSet::from([other_through]),
        "dropped alone: the seed's next use there takes the other address"
    );
    r.done().await;
}

/// A background step's end drops the site's token in the write that records its report, as a
/// task's step's does.
#[tokio::test]
#[ignore = "needs Valkey: set NR_PROGRESS_SMOKE_VALKEY"]
async fn a_background_steps_refusal_drops_the_sites_token_with_its_report() {
    use crate::model::{Failure, FailureReason, ScrapeJob};
    use crate::proxy_pool::ProxyStore;

    let r = valkey_rig().await;
    let origin = first_routes().site.origin;
    let proxies = crate::valkey::ValkeyProxyStore::new(r.kv.clone());
    let now = Clock::Wall.now_ms();
    let given = proxies
        .take_token(&take(&origin, now + 30_000, &[]), now)
        .await
        .unwrap();
    let id = uuid::Uuid::from_u128(95);
    let job = ScrapeJob {
        sheets: false,
        task_id: id,
        step_id: 0,
        delivers: crate::model::Delivers::Session,
        loads: crate::model::Loads::Least,
        url: format!("{origin}/p"),
        site: first_routes().site,
        country: None,
        proxy: None,
        route: crate::model::Route::New,
        capture_session: true,
        session_keep_ms: None,
        actions: Vec::new(),
        site_actions: None,
        may_ask_outside: false,
        deadline_at_ms: 10_000,
        traffic_left_bytes: 1 << 20,
    };
    let light = crate::model::made_up_kinds::light_a();
    assert!(r.tasks.offer_background(&light, &job, 1_000).await.unwrap());
    let spec = spec(scenarios::DEADLINE);
    let mut o = report(
        &spec,
        0,
        Some(Failure::new(FailureReason::Captcha, "a check")),
    );
    o.task_id = id;
    o.proxy_id = Some("rot".into());
    o.site_token = Some(given.token.clone());
    let background = crate::tasks::StepStart {
        background: true,
        ..crate::tasks::StepStart::default()
    };
    r.tasks.step_finished(&background, &o, 2_000).await.unwrap();
    assert!(
        proxies.site_tokens(&origin).await.unwrap().0.is_empty(),
        "dropped with the report"
    );
    r.done().await;
}

/// Owner, 2026-12-08: a step that won carrying a session whose page met a check first drops it
/// from the pool in the write that records its win, and no other session; the task is won.
#[tokio::test]
#[ignore = "needs Valkey: set NR_PROGRESS_SMOKE_VALKEY"]
async fn a_session_whose_page_met_a_check_first_leaves_the_pool_with_the_win() {
    use crate::model::CheckId;
    use crate::sessions::{PooledSession, SessionStore};

    let r = valkey_rig().await;
    let spec = spec(scenarios::DEADLINE);
    r.create(&spec).await;
    // Its steps carry the session `k`.
    let plan = first_routes();
    let pool = ValkeySessionStore::new(r.kv.clone());
    for key in ["k", "another"] {
        pool.add(
            &plan.site.origin,
            &PooledSession::new(captured(key), isp_proxy()),
            None,
        )
        .await
        .unwrap();
    }
    r.tasks
        .planned(&spec, &plan, 0, Counters::default(), 1_000)
        .await
        .unwrap();
    let mut past = report(&spec, 0, None);
    past.passed_check = Some(CheckId::from_static("passes-by-itself"));
    step_finished(&r, &past, 2_000).await;
    assert_eq!(
        stored_under(&r.kv, &plan.site.origin).await,
        ["another"],
        "the session put to a check is gone, the other stays"
    );
    let live = r.snapshot(spec.id).await.expect("the task is live");
    assert_eq!(live.winner, Some(0), "the step won all the same");
    r.done().await;
}

fn isp_proxy() -> crate::model::ProxyRef {
    crate::model::ProxyRef {
        id: "isp".into(),
        kind: crate::model::ProxyKind::Isp,
        sticky_ms: None,
        url: Some("http://isp.invalid:1".into()),
        market: None,
        place: None,
        group: None,
        exit_ip: None,
        token: None,
    }
}

/// A session a step captured is a stored bundle and nothing more until the step wins its task.
#[tokio::test]
#[ignore = "needs Valkey: set NR_PROGRESS_SMOKE_VALKEY"]
async fn only_a_winners_capture_joins_the_pool_and_with_its_exit() {
    use crate::model::{Failure, FailureReason};

    let r = valkey_rig().await;
    let pool = on_valkey(r.kv.clone());
    let mut plan = first_routes();
    plan.steps[1].proxy = Some(isp_proxy());
    let task = |id: u128| {
        let mut spec = spec(scenarios::DEADLINE);
        spec.id = uuid::Uuid::from_u128(id);
        spec
    };

    // Step 1 captures and fails; step 0 wins without a capture.
    let spec = task(1);
    r.create(&spec).await;
    r.tasks
        .planned(&spec, &plan, 0, Counters::default(), 1_000)
        .await
        .unwrap();
    let mut short = report(&spec, 1, Some(Failure::new(FailureReason::Blocked, "no")));
    short.session_captured = Some(captured("failed"));
    step_finished(&r, &short, 2_000).await;
    step_finished(&r, &report(&spec, 0, None), 2_100).await;
    assert!(pool.of(&plan.site.origin).await.unwrap().is_empty());

    // Step 0 wins; step 1 succeeds too late, with a capture.
    let spec = task(2);
    r.create(&spec).await;
    r.tasks
        .planned(&spec, &plan, 0, Counters::default(), 1_000)
        .await
        .unwrap();
    step_finished(&r, &report(&spec, 0, None), 2_000).await;
    let mut late = report(&spec, 1, None);
    late.session_captured = Some(captured("lost"));
    step_finished(&r, &late, 2_100).await;
    assert!(pool.of(&plan.site.origin).await.unwrap().is_empty());

    // Step 1 wins with its capture: in the pool, with its exit, as one value under the site's
    // origin.
    let spec = task(3);
    r.create(&spec).await;
    r.tasks
        .planned(&spec, &plan, 0, Counters::default(), 1_000)
        .await
        .unwrap();
    let mut won = report(&spec, 1, None);
    won.session_captured = Some(captured("won"));
    step_finished(&r, &won, 2_000).await;
    let sessions = pool.of(&plan.site.origin).await.unwrap();
    assert_eq!(sessions.len(), 1);
    let session = &sessions[0];
    assert_eq!(session.storage_key(), "won");
    assert_eq!(
        session.exit,
        isp_proxy(),
        "with the exit its step went out through"
    );
    assert_eq!(stored_under(&r.kv, &plan.site.origin).await, ["won"]);
    r.done().await;
}

/// The keys' expiries: the task's hash keeps the one it was created with, and the cancel marker
/// gets its own.
#[tokio::test]
#[ignore = "needs Valkey: set NR_PROGRESS_SMOKE_VALKEY"]
async fn the_task_and_its_cancel_marker_expire() {
    let r = valkey_rig().await;
    let spec = spec(scenarios::DEADLINE);
    r.create(&spec).await;
    let plan = first_routes();
    r.tasks
        .planned(&spec, &plan, 0, Counters::default(), 1_000)
        .await
        .unwrap();
    step_finished(&r, &report(&spec, 1, None), 3_000).await;
    let mut conn = r.kv.conn();
    let ttl: i64 = conn.ttl(keys::task_cancel(spec.id)).await.unwrap();
    assert!(0 < ttl && ttl <= 900, "{ttl}");
    let ttl: i64 = conn.ttl(keys::task(spec.id)).await.unwrap();
    assert!(3_600 < ttl && ttl <= 3_700, "{ttl}");
    r.done().await;
}
