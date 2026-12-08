//! Loading the seed file once.

use std::path::PathBuf;

use super::*;
use nr_shared::proxy_pool::Probe;
use nr_shared::stores::Stores;
use nr_shared::time::Clock;
use nr_shared::valkey::Kv;
use nr_shared::valkey::keys;
use nr_testing::machine::places;

const SEEDS: &str = "- id: isp-a\n  kind: isp\n  url: http://u:p@203.0.113.1:8080\n- id: rot-b\n  kind: rotating\n  url: http://u-{session}:p@gw.example.invalid:7000\n  sticky_ms: 60000\n";

/// The seed file's seeds as a worker reads them.
fn seed_file_of(text: &str) -> Vec<ProxySeed> {
    let path = std::path::Path::new("proxies.yaml");
    seed_file::parse(path, text).unwrap().unwrap()
}

/// Where a test's seed file goes (not written yet).
fn seed_file_at(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nr-seed-{name}-{}",
        nr_shared::time::Clock::Wall.new_id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("proxies.yaml")
}

async fn fresh_valkey() -> Kv {
    let url = std::env::var("NR_SEED_SMOKE_VALKEY").expect("NR_SEED_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    kv.clear_keys(&[
        keys::PROXY_SEEDS,
        keys::PROXY_RANK,
        keys::PROXY_SEED_FILE_LOADED,
    ])
    .await;
    kv
}

async fn ids(pool: &ProxyPool) -> Vec<String> {
    pool.store
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|s| s.seed.id)
        .collect()
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SEED_SMOKE_VALKEY"]
async fn seed_file_loads_once() {
    let kv = fresh_valkey().await;
    // Two workers sharing one Valkey.
    let (a, b) = (
        ProxyPool::new(
            &Stores::on(kv.clone(), Clock::Wall),
            "http://unused.invalid/".into(),
            "http://unused.invalid/".into(),
            places(8),
        ),
        ProxyPool::new(
            &Stores::on(kv.clone(), Clock::Wall),
            "http://unused.invalid/".into(),
            "http://unused.invalid/".into(),
            places(8),
        ),
    );
    a.ensure_local().await.unwrap();

    // No file: nothing loaded, and no marker, so a file added later loads.
    let path = seed_file_at("load");
    a.load_seed_file(&path).await.unwrap();
    assert!(!a.store.seed_file_loaded().await.unwrap());
    assert_eq!(ids(&a).await, ["local"]);

    // Both start together: the file is loaded exactly once.
    std::fs::write(&path, SEEDS).unwrap();
    let file = seed_file_of(SEEDS);
    let (x, y) = tokio::join!(
        a.store.load_seed_file(&file, 1),
        b.store.load_seed_file(&file, 1)
    );
    let loads: Vec<_> = [x.unwrap(), y.unwrap()].into_iter().flatten().collect();
    assert_eq!(loads, [Vec::<String>::new()], "one load, nothing kept");
    assert_eq!(ids(&a).await, ["isp-a", "local", "rot-b"]);
    let stored = a.store.get("rot-b").await.unwrap().unwrap();
    assert!(
        !stored.healthy && stored.checked_at_ms.is_none(),
        "stored unchecked"
    );

    // Deleted through the API, then the workers restart: it stays deleted.
    assert!(a.store.delete("isp-a").await.unwrap());
    a.load_seed_file(&path).await.unwrap();
    b.load_seed_file(&path).await.unwrap();
    assert_eq!(ids(&a).await, ["local", "rot-b"]);

    // After the first load the file is not read again, not even to validate.
    std::fs::write(&path, "- id: local\n  kind: local\n").unwrap();
    a.load_seed_file(&path).await.unwrap();
    assert_eq!(ids(&a).await, ["local", "rot-b"]);

    // A seed already stored (made through the API before the file was ever loaded) is kept as
    // stored.
    let kv = fresh_valkey().await;
    let pool = ProxyPool::new(
        &Stores::on(kv, Clock::Wall),
        "http://unused.invalid/".into(),
        "http://unused.invalid/".into(),
        places(8),
    );
    let api_made = ProxySeed {
        id: "isp-a".into(),
        kind: nr_shared::model::ProxyKind::Isp,
        url: Some("http://other:1".into()),
        market: None,
        sticky_ms: None,
        group: None,
    };
    pool.store
        .put(&ProxyState::new(api_made.clone()))
        .await
        .unwrap();
    let kept = pool
        .store
        .load_seed_file(&seed_file_of(SEEDS), 1)
        .await
        .unwrap();
    assert_eq!(kept, Some(vec!["isp-a".to_string()]));
    assert_eq!(
        pool.store.get("isp-a").await.unwrap().unwrap().seed,
        api_made
    );
    assert!(pool.store.get("rot-b").await.unwrap().is_some());
}

/// A round whose every check failed reached no check service.
#[tokio::test]
#[ignore = "needs Valkey: set NR_SEED_SMOKE_VALKEY"]
async fn a_round_that_reached_no_check_service_is_an_error() {
    let kv = fresh_valkey().await;
    // Nothing listens on the discard port: every check is refused.
    let pool = ProxyPool::new(
        &Stores::on(kv, Clock::Wall),
        "http://127.0.0.1:9/json".into(),
        "http://127.0.0.1:9/down".into(),
        places(8),
    );
    let probe = Probe {
        latency_ms: 40,
        download: Ok(1_000),
        exit_ip: Some("203.0.113.7".into()),
        place: None,
    };
    let healthy = ProxyState::new(ProxySeed::local()).checked(Ok(probe), 1_000);
    pool.store.put(&healthy).await.unwrap();

    let errors = nr_testing::logs::errors();
    pool.check_all().await.unwrap();
    assert!(
        errors.said(&["the check service was not reached", "local: no answer: "]),
        "{:?}",
        errors.lines()
    );
    assert_eq!(pool.store.get("local").await.unwrap(), Some(healthy));
}
