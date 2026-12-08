#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::*;
use crate::interfaces::bundle::SessionState;
use nr_shared::tasks::ends;
use nr_testing::kinds::heavy_a;

/// A bundle whose one localStorage value has `size` bytes.
fn bundle(size: usize) -> Arc<SessionBundle> {
    let state = SessionState {
        local_storage: [(
            "https://a.example".to_string(),
            [("k".to_string(), "x".repeat(size))].into(),
        )]
        .into(),
        ..SessionState::default()
    };
    Arc::new(SessionBundle::new(
        "https://a.example",
        1,
        crate::interfaces::bundle::sample::captured(state),
    ))
}

/// A load that counts its runs and takes 10 ms (simulated).
async fn counted(runs: &AtomicUsize, size: usize) -> Result<Arc<SessionBundle>, LoadError> {
    runs.fetch_add(1, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(10)).await;
    Ok(bundle(size))
}

#[tokio::test(start_paused = true)]
async fn concurrent_loads_of_one_key_fetch_once() {
    let cache = BundleCache::new(1 << 20);
    let runs = AtomicUsize::new(0);
    let (a, b, c) = tokio::join!(
        cache.get_or_load("k", counted(&runs, 100)),
        cache.get_or_load("k", counted(&runs, 100)),
        cache.get_or_load("k", counted(&runs, 100)),
    );
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert!(Arc::ptr_eq(&a.unwrap(), &b.unwrap()));
    assert!(c.is_ok());
    cache.get_or_load("k", counted(&runs, 100)).await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1, "kept");
}

#[tokio::test(start_paused = true)]
async fn a_failed_load_is_not_kept() {
    let cache = BundleCache::new(1 << 20);
    let err = cache
        .get_or_load("k", async { Err(LoadError::Unavailable("gone".into())) })
        .await
        .unwrap_err();
    assert!(
        matches!(&err, LoadError::Unavailable(e) if e == "gone"),
        "{err}"
    );
    let runs = AtomicUsize::new(0);
    cache.get_or_load("k", counted(&runs, 10)).await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn the_total_unpacked_size_is_bounded() {
    let cache = BundleCache::new(100_000);
    let runs = AtomicUsize::new(0);
    for key in ["a", "b", "c"] {
        cache
            .get_or_load(key, counted(&runs, 40_000))
            .await
            .unwrap();
    }
    cache.bundles.run_pending_tasks().await;
    assert!(
        cache.bundles.weighted_size() <= 100_000,
        "{}",
        cache.bundles.weighted_size()
    );
    assert_eq!(cache.bundles.entry_count(), 2, "one had to go");
    let too_big = AtomicUsize::new(0);
    cache
        .get_or_load("huge", counted(&too_big, 200_000))
        .await
        .unwrap();
    cache.bundles.run_pending_tasks().await;
    assert!(!cache.bundles.contains_key("huge"), "larger than the cache");
}

#[tokio::test(start_paused = true)]
async fn a_refused_session_is_dropped() {
    let cache = BundleCache::new(1 << 20);
    let runs = AtomicUsize::new(0);
    cache.get_or_load("k", counted(&runs, 10)).await.unwrap();
    cache.forget("k").await;
    cache.get_or_load("k", counted(&runs, 10)).await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 2, "loaded again");
}

#[test]
fn a_bundle_not_loaded_fails_the_step_typed() {
    let session = SessionRef {
        storage_key: "s/k".into(),
        scraper: nr_testing::kinds::heavy_a(),
        created_at_ms: 1,
        expires_at_ms: 2,
        proven: false,
    };
    // The worker could not hand it over.
    let f = LoadError::Unavailable("worker: 503".into()).failure(&session);
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (FailureReason::Unavailable, Some(&WaitedOn::Session))
    );
    assert!(
        !ends::of(&f).kills_session && f.message.contains("s/k"),
        "{}",
        f.message
    );
    // Gone, or no bundle this scraper reads: the session is unusable.
    let f = LoadError::Unusable("version 2".into()).failure(&session);
    assert_eq!(f.reason, FailureReason::SessionUnusable);
    assert!(ends::of(&f).kills_session);
}

/// The requests a stand-in worker got on its session route.
type Stored = Arc<std::sync::Mutex<Vec<(String, String)>>>;

/// A worker that keeps every bundle 600 s from the unix time 1 000 s.
async fn worker() -> (WorkerClient, Stored) {
    use axum::extract::{Path, Query, State};
    use std::collections::HashMap;

    async fn store(
        State(stored): State<Stored>,
        Path(key): Path<String>,
        Query(query): Query<HashMap<String, String>>,
    ) -> axum::Json<nr_shared::storage::StoredBundle> {
        let keep = query.get("keep_ms").cloned().unwrap_or_default();
        stored.lock().unwrap().push((key.clone(), keep));
        axum::Json(nr_shared::storage::StoredBundle {
            storage_key: key,
            expires_at_ms: 1_600_000,
        })
    }
    let stored = Stored::default();
    let app = axum::Router::new()
        .route("/internal/sessions/{*key}", axum::routing::put(store))
        .with_state(stored.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (WorkerClient::new(reqwest::Client::new(), &url), stored)
}

#[tokio::test]
async fn the_scraper_makes_the_bundles_key_and_hands_it_to_the_worker_with_the_data() {
    let (worker, stored) = worker().await;
    let bundle = (*bundle(10)).clone();
    let session = store(&worker, &heavy_a(), 21_600_000, bundle)
        .await
        .unwrap();
    // The key is a session bundle's, made here.
    assert!(
        nr_shared::storage::key::is_session(&session.storage_key),
        "{}",
        session.storage_key
    );
    assert_eq!(
        *stored.lock().unwrap(),
        [(session.storage_key.clone(), "21600000".to_string())]
    );
    assert_eq!(
        (
            session.scraper.clone(),
            session.created_at_ms,
            session.expires_at_ms
        ),
        (heavy_a(), 1, 1_600_000)
    );
    assert!(!session.proven);
    // Each capture gets a key of its own.
    let again = store(&worker, &heavy_a(), 21_600_000, (*self::bundle(10)).clone())
        .await
        .unwrap();
    assert_ne!(again.storage_key, session.storage_key);
}
