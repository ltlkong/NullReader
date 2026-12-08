//! The worker's session pool against a real Valkey and Postgres (ignored by
//! default):
//!
//! `NR_SESSIONS_SMOKE_VALKEY=redis://valkey:6379/15
//! NR_REPO_SMOKE_POSTGRES=postgres://nullreader:nullreader@postgres:5432/postgres
//! cargo test -p nr-worker -- --ignored sessions::live --test-threads=1`
//!
//! Use a scratch Valkey database: its bundle timetable is deleted.

use bytes::Bytes;
use nr_shared::model::{
    ProxyKind, ProxyRef, ScraperKind, SessionRef, SiteKeys, StepRecord, TaskResult,
};
use nr_shared::sessions::PooledSession;
use nr_shared::stores::Stores;
use nr_shared::time::Clock;
use nr_shared::valkey::Kv;
use nr_shared::valkey::keys;

use super::bundles::{self, Stored, delete};
use super::{SESSION_TYPE, SessionBundles};
use crate::services::storage::memory::{artifact, fixture, holds};
use nr_shared::records as tasks;
use nr_testing::records::{NOTE_WRITES, Scratch, snapshot, spec, succeeded, writes};

async fn valkey() -> Kv {
    let url = std::env::var("NR_SESSIONS_SMOKE_VALKEY").expect("NR_SESSIONS_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    kv.clear_keys(&[&keys::timetable(bundles::TIMETABLE)]).await;
    kv
}

/// The bundle timetable's entries due at `now_ms`, taken out.
async fn taken(timetable: &dyn nr_shared::sched::TimetableStore, now_ms: u64) -> Vec<Stored> {
    timetable
        .take_due(now_ms, 10, None)
        .await
        .unwrap()
        .iter()
        .map(|entry| serde_json::from_str(entry).unwrap())
        .collect()
}

fn body() -> impl futures::Stream<Item = Result<Bytes, std::io::Error>> + Unpin {
    futures::stream::iter([Ok(Bytes::from_static(b"a bundle"))])
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SESSIONS_SMOKE_VALKEY"]
async fn a_bundle_is_stored_under_its_scrapers_key_and_deleted_when_it_expires() {
    const T: u64 = 1_790_000_000_000;

    let kv = valkey().await;
    let fx = fixture(&["l1", "l2"], false);
    let pool = SessionBundles::new(
        fx.storage.clone(),
        &Stores::on(kv.clone(), Clock::simulated(T)),
    );

    // The scraper that captured the session made the key.
    let key = nr_shared::storage::key::session(T);
    let stored = pool.store(&key, 60_000, body()).await.unwrap();
    assert_eq!(stored.storage_key, key);
    assert_eq!(stored.expires_at_ms, T + 60_000);
    let placed = fx.storage.placed(&key).to_string();
    assert!(holds(fx.local(&placed), &key).await);
    let blob = fx.storage.open(&key).await.unwrap().expect("stored");
    assert_eq!(blob.content_type, SESSION_TYPE);
    // Only a session bundle's key is taken.
    let not_a_bundle = artifact(nr_shared::time::Clock::Wall.new_id(), 0);
    assert!(pool.store(&not_a_bundle, 60_000, body()).await.is_err());

    // Its expiry is in the timetable from when it was stored.
    let timetable = Stores::on(kv.clone(), Clock::Wall).timetable(bundles::TIMETABLE);
    assert_eq!(timetable.earliest().await.unwrap(), Some(T + 60_000));
    let early: Vec<Stored> = taken(timetable.as_ref(), T + 59_999).await;
    assert!(early.is_empty());
    // At its expiry it is deleted, and nothing is left to wait for.
    let due: Vec<Stored> = taken(timetable.as_ref(), T + 60_000).await;
    assert_eq!(
        due,
        [Stored {
            storage_key: key.clone(),
        }]
    );
    delete(&fx.storage, &due[0]).await.unwrap();
    assert!(!holds(fx.local(&placed), &key).await);
    assert_eq!(timetable.earliest().await.unwrap(), None);
    kv.clear_keys(&[&keys::timetable(bundles::TIMETABLE)]).await;
}

/// A task whose winning step captured a session.
#[tokio::test]
#[ignore = "needs Valkey and Postgres: set NR_SESSIONS_SMOKE_VALKEY and NR_REPO_SMOKE_POSTGRES"]
async fn a_task_that_captured_a_session_writes_postgres_twice() {
    let kv = valkey().await;
    let pg = Scratch::new("session_capture").await;
    sqlx::raw_sql(NOTE_WRITES).execute(&pg.db).await.unwrap();
    let fx = fixture(&["l1"], false);
    // The worker's storage with the task database behind it, as it runs.
    let storage = crate::services::storage::StorageService::new(fx.storage.storages().clone());
    let pool = SessionBundles::new(storage.clone(), &Stores::on(kv.clone(), Clock::Wall));

    // 1. The planner creates the task.
    let id = nr_shared::time::Clock::Wall.new_id();
    let spec = spec(id);
    tasks::insert(&pg.db, &spec).await.unwrap();

    // While it runs: the browser step captures a session, makes the bundle's key and hands it to
    // the worker with the bundle...
    let kind = ScraperKind::parse("heavy-a").unwrap();
    let key = nr_shared::storage::key::session(Clock::Wall.now_ms());
    let stored = pool.store(&key, 600_000, body()).await.unwrap();
    let captured = SessionRef {
        storage_key: stored.storage_key,
        scraper: kind.clone(),
        created_at_ms: Clock::Wall.now_ms(),
        expires_at_ms: stored.expires_at_ms,
        proven: false,
    };
    // ...the step wins, and its session joins the pool with its exit...
    let site = SiteKeys {
        origin: spec.origin.clone().unwrap(),
        template: None,
    };
    let exit = ProxyRef {
        id: "local".into(),
        kind: ProxyKind::Local,
        sticky_ms: None,
        url: None,
        market: None,
        place: None,
        group: None,
        exit_ip: None,
        token: None,
    };
    let sessions = Stores::on(kv.clone(), Clock::Wall).sessions();
    sessions
        .add(
            &site.origin,
            &PooledSession::new(captured.clone(), exit),
            None,
        )
        .await
        .unwrap();
    // ...and a later step reads the bundle back by its key.
    assert!(storage.open(&key).await.unwrap().is_some());

    // 2. The planner writes the finished task, the capture in its record.
    let mut won = succeeded(id);
    if let TaskResult::Success {
        scraper: won_kind, ..
    } = &mut won
    {
        *won_kind = Some(kind);
    }
    let mut attempt: StepRecord = serde_json::from_value(serde_json::json!({
        "task_id": id, "step_id": 0, "kind": "heavy-a",
        "url": spec.url, "site": site,
        "proxy_id": "local", "state": "new", "http_status": 200, "failure": null,
        "timings": {"ttfb_ms": null, "fetch_ms": null, "total_ms": 1}, "bytes": 1,
        "session_captured": null,
    }))
    .unwrap();
    attempt.artifacts = won.artifacts().to_vec();
    attempt.session_captured = Some(captured);
    let mut snap = snapshot(&spec, &won);
    snap.attempts = vec![attempt];
    tasks::finish(&pg.db, &snap, &won, Clock::Wall.now_ms())
        .await
        .unwrap();

    assert_eq!(
        writes(&pg.db).await,
        [
            ("tasks".to_string(), "INSERT".to_string()),
            ("tasks".to_string(), "UPDATE".to_string()),
        ],
        "created, finished, and nothing in between"
    );
    // The capture is part of the finished task's record.
    let kept: Option<String> = sqlx::query_scalar(
        "SELECT attempts -> 0 -> 'session_captured' ->> 'storage_key' FROM tasks WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&pg.db)
    .await
    .unwrap();
    assert_eq!(kept.as_deref(), Some(key.as_str()));

    sessions.discard(&site.origin, &key).await.unwrap();
    kv.clear_keys(&[&keys::timetable(bundles::TIMETABLE)]).await;
    pg.drop_now().await;
}
