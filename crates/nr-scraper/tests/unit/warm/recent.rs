#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

use super::*;

/// Room enough for every origin these tests touch.
const ROOM: u64 = 1 << 20;

/// A warm state on `origin`, out directly.
fn key(origin: &str) -> WarmKey {
    WarmKey {
        origin: origin.into(),
        exit: None,
    }
}

/// The origins kept, as the registry is told.
fn origins(recent: &RecentWarm) -> Vec<String> {
    recent.keys().into_iter().map(|k| k.origin).collect()
}

#[tokio::test(start_paused = true)]
async fn forgets_after_ttl_and_refreshes_on_touch() {
    let recent = RecentWarm::new(Duration::from_secs(90), ROOM);
    recent.touch(key("https://a.com"));
    tokio::time::advance(Duration::from_secs(60)).await;
    recent.touch(key("https://b.com"));
    recent.touch(key("https://a.com"));
    tokio::time::advance(Duration::from_secs(60)).await;
    assert_eq!(
        origins(&recent),
        vec!["https://a.com".to_string(), "https://b.com".to_string()]
    );
    assert!(recent.holds("https://a.com", None));
    tokio::time::advance(Duration::from_secs(30)).await;
    assert!(recent.keys().is_empty());
    assert!(!recent.holds("https://a.com", None));
}

/// A state is its origin through its exit.
#[tokio::test(start_paused = true)]
async fn each_exit_keeps_a_warm_state_of_its_own() {
    let recent = RecentWarm::new(Duration::from_secs(90), ROOM);
    let rotating = |token: &str| nr_shared::model::ProxyRef {
        id: "rot".into(),
        kind: nr_shared::model::ProxyKind::Rotating,
        sticky_ms: Some(600_000),
        url: Some(format!("http://u-{token}:pw@gw:7000")),
        market: None,
        place: None,
        group: None,
        exit_ip: None,
    };
    let through = |token: &str, bound_at_ms| WarmKey {
        exit: Some(nr_shared::model::ExitBinding {
            proxy: rotating(token),
            bound_at_ms,
        }),
        ..key("https://a.com")
    };
    recent.touch(through("t1", 1));
    assert!(recent.holds("https://a.com", Some(&rotating("t1"))));
    assert!(!recent.holds("https://a.com", Some(&rotating("t2"))));
    assert!(!recent.holds("https://a.com", None));
    recent.touch(through("t1", 5));
    let kept = recent.keys();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].exit.as_ref().map(|e| e.bound_at_ms), Some(5));
}

#[tokio::test(start_paused = true)]
async fn the_sweeper_forgets_a_warm_state_when_it_expires_and_says_so() {
    let recent = Arc::new(RecentWarm::new(Duration::from_secs(90), ROOM));
    let changes = recent.changes();
    let sweeper = crate::warm::spawn_sweeper(Arc::downgrade(&recent));
    recent.touch(key("https://a.com"));
    tokio::time::timeout(Duration::ZERO, changes_heard(&changes))
        .await
        .expect("a new origin is a change");
    tokio::time::sleep(Duration::from_secs(60)).await;
    recent.touch(key("https://a.com"));
    tokio::time::sleep(Duration::from_secs(89)).await;
    assert_eq!(recent.seen().at.len(), 1, "touched again: not yet");
    tokio::time::sleep(Duration::from_secs(1)).await;
    crate::warm::sweeper::let_it_run().await;
    assert!(recent.seen().at.is_empty(), "forgotten at its expiry");
    assert_eq!(recent.seen().bytes, 0, "and what it weighed");
    tokio::time::timeout(Duration::ZERO, changes_heard(&changes))
        .await
        .expect("forgetting it is a change");
    sweeper.abort();
}

async fn changes_heard(changes: &Changes) {
    changes.heard().await;
}

#[tokio::test(start_paused = true)]
async fn bounded_by_bytes_the_stalest_dropped_first() {
    let one = u64::from(weight(&key("https://a.com"), &Instant::now()));
    let recent = RecentWarm::new(Duration::from_secs(90), 2 * one);
    for origin in ["https://a.com", "https://b.com", "https://c.com"] {
        recent.touch(key(origin));
        tokio::time::advance(Duration::from_secs(1)).await;
    }
    assert_eq!(
        origins(&recent),
        vec!["https://b.com".to_string(), "https://c.com".to_string()]
    );
    assert_eq!(recent.seen().bytes, 2 * one);
}
