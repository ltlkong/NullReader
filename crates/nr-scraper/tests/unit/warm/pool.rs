#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

use super::*;

type Disposed = Arc<Mutex<Vec<&'static str>>>;

/// A warm state on `origin`, out directly.
fn key(origin: &str) -> WarmKey {
    WarmKey {
        origin: origin.into(),
        exit: None,
    }
}

/// The exit of the rotating seed `rot` through the site token `token`.
fn rotating(token: &str) -> ProxyRef {
    ProxyRef {
        id: "rot".into(),
        kind: nr_shared::model::ProxyKind::Rotating,
        sticky_ms: Some(600_000),
        url: Some(format!("http://u-{token}:pw@gw:7000")),
        market: None,
        place: None,
        group: None,
        exit_ip: None,
        token: Some(nr_shared::model::SiteToken {
            token: token.into(),
            given_at_ms: 1,
        }),
    }
}

/// The origins `pool` holds a warm state on, as the registry is told.
fn origins<T: Send + 'static>(pool: &WarmPool<T>) -> Vec<String> {
    pool.keys().into_iter().map(|k| k.origin).collect()
}

fn pool(max_parked: usize, idle_ms: u64, max_uses: u32) -> (WarmPool<&'static str>, Disposed) {
    let disposed: Disposed = Arc::default();
    let sink = disposed.clone();
    let limits = WarmLimits {
        max_parked,
        idle_ttl: Duration::from_millis(idle_ms),
        max_uses,
    };
    (
        WarmPool::new(limits, move |v| sink.lock().unwrap().push(v)),
        disposed,
    )
}

#[test]
fn take_is_exclusive_and_keyed_by_exit() {
    let (pool, _) = pool(4, 60_000, 10);
    let through = |token: &str| WarmKey {
        exit: Some(rotating(token)),
        ..key("https://a.com")
    };
    pool.park(through("sess1"), "a1", 1, 1);
    assert!(
        pool.take("https://a.com", Some(&rotating("sess2")))
            .is_none(),
        "another exit of the same seed"
    );
    assert!(pool.take("https://a.com", None).is_none(), "directly");
    let lease = pool
        .take("https://a.com", Some(&rotating("sess1")))
        .unwrap();
    assert_eq!((lease.value, lease.uses), ("a1", 1));
    // Taken: a concurrent job for the same key finds nothing.
    assert!(
        pool.take("https://a.com", Some(&rotating("sess1")))
            .is_none()
    );
    assert!(pool.keys().is_empty());
}

#[tokio::test(start_paused = true)]
async fn idle_ttl_expires() {
    let (pool, disposed) = pool(4, 60_000, 10);
    pool.park(key("https://a.com"), "a1", 1, 1);
    tokio::time::advance(Duration::from_secs(59)).await;
    assert_eq!(origins(&pool), vec!["https://a.com".to_string()]);
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(pool.keys().is_empty());
    assert!(pool.take("https://a.com", None).is_none());
    assert_eq!(*disposed.lock().unwrap(), vec!["a1"]);
}

#[tokio::test(start_paused = true)]
async fn purge_closes_idle_without_traffic() {
    let (pool, disposed) = pool(4, 10_000, 10);
    pool.park(key("https://a.com"), "a1", 1, 1);
    tokio::time::advance(Duration::from_secs(5)).await;
    pool.park(key("https://b.com"), "b1", 1, 1);
    tokio::time::advance(Duration::from_secs(6)).await;
    pool.purge();
    assert_eq!(*disposed.lock().unwrap(), vec!["a1"]);
    assert_eq!(origins(&pool), vec!["https://b.com".to_string()]);
}

#[tokio::test(start_paused = true)]
async fn lru_eviction() {
    let (pool, disposed) = pool(2, 60_000, 10);
    pool.park(key("https://a.com"), "a", 1, 1);
    tokio::time::advance(Duration::from_secs(1)).await;
    pool.park(key("https://b.com"), "b", 1, 1);
    // Reusing `a` makes it the most recently parked.
    let a = pool.take("https://a.com", None).unwrap();
    pool.park(key("https://a.com"), a.value, a.uses + 1, 1);
    pool.park(key("https://c.com"), "c", 1, 1);
    assert_eq!(*disposed.lock().unwrap(), vec!["b"]);
    assert_eq!(
        origins(&pool),
        vec!["https://a.com".to_string(), "https://c.com".to_string()]
    );
}

#[test]
fn max_uses_retires_the_page() {
    let (pool, disposed) = pool(4, 60_000, 3);
    pool.park(key("https://a.com"), "a", 2, 1);
    let lease = pool.take("https://a.com", None).unwrap();
    pool.park(key("https://a.com"), lease.value, lease.uses + 1, 1);
    assert!(pool.keys().is_empty());
    assert_eq!(*disposed.lock().unwrap(), vec!["a"]);
}

#[test]
fn browser_replacement_invalidates() {
    let (pool, disposed) = pool(4, 60_000, 10);
    pool.park(key("https://a.com"), "old", 1, 1);
    // A job took a page from generation 1 before the browser died...
    pool.park(key("https://b.com"), "in-flight", 1, 1);
    let in_flight = pool.take("https://b.com", None).unwrap();
    pool.retire(1);
    assert_eq!(*disposed.lock().unwrap(), vec!["old"]);
    assert!(pool.keys().is_empty());
    // ...and cannot park it afterwards.
    pool.park(
        key("https://b.com"),
        in_flight.value,
        in_flight.uses + 1,
        in_flight.generation,
    );
    assert!(pool.keys().is_empty());
    pool.park(key("https://c.com"), "new", 1, 2);
    assert_eq!(origins(&pool), vec!["https://c.com".to_string()]);
    assert_eq!(*disposed.lock().unwrap(), vec!["old", "in-flight"]);
}

#[test]
fn same_key_holds_several_pages() {
    let (pool, _) = pool(4, 60_000, 10);
    pool.park(key("https://a.com"), "first", 1, 1);
    pool.park(key("https://a.com"), "second", 1, 1);
    assert_eq!(pool.take("https://a.com", None).unwrap().value, "second");
    assert_eq!(pool.take("https://a.com", None).unwrap().value, "first");
    assert_eq!(pool.drain().len(), 0);
}

/// The sweeper closes each idle page when it expires, and waits for a page while none is parked.
#[tokio::test(start_paused = true)]
async fn the_sweeper_closes_each_page_when_it_expires() {
    let disposed: Disposed = Arc::default();
    let sink = disposed.clone();
    let limits = WarmLimits {
        max_parked: 4,
        idle_ttl: Duration::from_secs(30),
        max_uses: 10,
    };
    let pool = Arc::new(WarmPool::new(limits, move |v| sink.lock().unwrap().push(v)));
    let sweeper = crate::warm::spawn_sweeper(Arc::downgrade(&pool));
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    pool.park(key("https://a.com"), "a", 1, 1);
    tokio::time::sleep(Duration::from_secs(10)).await;
    pool.park(key("https://b.com"), "b", 1, 1);
    tokio::time::sleep(Duration::from_millis(19_999)).await;
    assert!(disposed.lock().unwrap().is_empty());
    tokio::time::sleep(Duration::from_millis(1)).await;
    crate::warm::let_it_run().await;
    assert_eq!(*disposed.lock().unwrap(), vec!["a"], "at its expiry");
    assert_eq!(origins(&pool), vec!["https://b.com".to_string()]);
    tokio::time::sleep(Duration::from_secs(10)).await;
    crate::warm::let_it_run().await;
    assert_eq!(*disposed.lock().unwrap(), vec!["a", "b"]);
    sweeper.abort();
}
