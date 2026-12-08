use crate::model::Country;
use std::collections::HashMap;

use super::*;
use crate::model::ProxyKind;
use crate::proxy_pool::choice::Exits;
use crate::sessions::MemorySessionStore;
use crate::sessions::pick::sample::{seed, session};
use crate::time::Clock;

/// When the tests run.
const NOW: u64 = 1_700_000_000_000;

/// The site's origin, every page of which reuses its sessions.
const SITE: &str = "https://a.example";

async fn pool() -> (HeldSessions, Arc<MemorySessionStore>) {
    let store = Arc::new(MemorySessionStore::default());
    let pool = HeldSessions::new(
        store.clone(),
        Clock::simulated(NOW),
        &SiteHoldings::of(1 << 24),
    );
    pool.follow(CancellationToken::new()).await;
    (pool, store)
}

fn keys(picked: &Picked) -> Vec<&str> {
    picked.usable().iter().map(|s| s.storage_key()).collect()
}

/// What the pool lends `ask` for the site now, as a planner picks it.
async fn pick(pool: &HeldSessions, ask: &Ask<'_>) -> Picked {
    pool.site(SITE).await.unwrap().pick(ask)
}

#[tokio::test]
async fn sessions_are_read_once_then_picked_from_memory_kept_by_changes() {
    let (pool, store) = pool().await;
    let seeds = [
        seed("isp-1", ProxyKind::Isp, None),
        seed("isp-2", ProxyKind::Isp, None),
    ];
    let now = NOW;
    let ask = Ask {
        country: Country::from_static("US"),
        seeds: &seeds,
        exits: Exits::Any,
        now_ms: now,
    };
    store
        .add(SITE, &session("a", &seeds[0], now), None)
        .await
        .unwrap();
    assert_eq!(keys(&pick(&pool, &ask).await), ["a"]);
    assert_eq!(store.reads(), 1, "the origin, at once");
    // What is written from now on is heard, not read.
    store
        .add(SITE, &session("b", &seeds[1], now), None)
        .await
        .unwrap();
    assert_eq!(pick(&pool, &ask).await.usable().len(), 2);
    store.discard(SITE, "a").await.unwrap();
    assert_eq!(keys(&pick(&pool, &ask).await), ["b"]);
    store
        .add(SITE, &session("c", &seeds[0], now), Some("b"))
        .await
        .unwrap();
    assert_eq!(keys(&pick(&pool, &ask).await), ["c"], "b replaced");
    let known = KnownLifetime {
        ms: 1,
        forgotten_at_ms: now + 1_000_000,
    };
    store
        .set_lifetime(SITE, Country::from_static("US"), Some(known))
        .await
        .unwrap();
    let later = Ask {
        now_ms: now + 1,
        ..ask
    };
    assert!(pick(&pool, &later).await.usable().is_empty());
    store
        .set_lifetime(SITE, Country::from_static("US"), None)
        .await
        .unwrap();
    assert_eq!(keys(&pick(&pool, &later).await), ["c"]);
    assert_eq!(store.reads(), 1, "never read again");
}

#[tokio::test]
async fn successive_requests_for_a_site_spread_over_its_sessions() {
    let (pool, store) = pool().await;
    let seeds = [
        seed("isp-1", ProxyKind::Isp, None),
        seed("isp-2", ProxyKind::Isp, None),
        seed("isp-3", ProxyKind::Isp, None),
    ];
    let now = NOW;
    for (key, seed) in ["a", "b", "c"].iter().zip(&seeds) {
        store
            .add(SITE, &session(key, seed, now), None)
            .await
            .unwrap();
    }
    let ask = Ask {
        country: Country::from_static("US"),
        seeds: &seeds,
        exits: Exits::Any,
        now_ms: now,
    };
    let mut given: HashMap<String, usize> = HashMap::new();
    for _ in 0..30 {
        let picked = pick(&pool, &ask).await;
        *given
            .entry(picked.usable()[0].storage_key().to_string())
            .or_default() += 1;
    }
    assert_eq!(given.len(), 3);
    assert!(given.values().all(|n| *n == 10), "{given:?}");
}

#[tokio::test]
async fn a_deleted_seeds_sessions_leave_the_pool() {
    let (pool, store) = pool().await;
    let seeds = [
        seed("isp-1", ProxyKind::Isp, None),
        seed("isp-2", ProxyKind::Isp, None),
    ];
    let now = NOW;
    store
        .add(SITE, &session("a", &seeds[0], now), None)
        .await
        .unwrap();
    store
        .add(SITE, &session("b", &seeds[1], now), None)
        .await
        .unwrap();
    assert_eq!(pool.of(SITE).await.unwrap().len(), 2);
    assert_eq!(store.exit_gone("isp-1").await.unwrap(), 1);
    let left = pool.of(SITE).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].storage_key(), "b");
}

/// A lifetime is the site's for the tasks of one country.
#[tokio::test]
async fn a_lifetime_holds_for_its_country_alone() {
    let (pool, store) = pool().await;
    let seeds = [seed("isp", ProxyKind::Isp, None)];
    store
        .add(SITE, &session("a", &seeds[0], NOW), None)
        .await
        .unwrap();
    let known = KnownLifetime {
        ms: 1_000,
        forgotten_at_ms: NOW + 1_000_000,
    };
    store
        .set_lifetime(SITE, Country::from_static("DE"), Some(known))
        .await
        .unwrap();
    let at = |country| Ask {
        country,
        seeds: &seeds,
        exits: Exits::Any,
        now_ms: NOW + 1_000,
    };
    let de = pick(&pool, &at(Country::from_static("DE"))).await;
    assert!(de.usable().is_empty(), "as old as it lives for DE");
    assert_eq!(de.lifetime_ms, Some(1_000));
    let us = pick(&pool, &at(Country::from_static("US"))).await;
    assert_eq!(keys(&us), ["a"], "not measured for US");
    assert_eq!(us.lifetime_ms, None);
}
