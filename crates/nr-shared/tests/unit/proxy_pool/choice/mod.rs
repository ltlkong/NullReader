use crate::model::{ExitPlace, GeoPoint, ProxyKind, ProxySeed};
use crate::proxy_pool::{MemoryProxyStore, Probe, SeedUsage, SiteMarks};

use super::*;

fn berlin() -> ExitPlace {
    ExitPlace {
        country: Some("DE".into()),
        timezone: Some("Europe/Berlin".into()),
        location: Some(GeoPoint {
            latitude: 52.52,
            longitude: 13.405,
        }),
    }
}

#[test]
fn a_site_may_use_the_exits_its_host_and_the_setting_allow() {
    let kinds = [ProxyKind::Local, ProxyKind::Isp, ProxyKind::Rotating];
    let allowed = |origin: &str, use_local: bool| -> Vec<ProxyKind> {
        let exits = Exits::to(origin, use_local);
        kinds.into_iter().filter(|k| exits.allows(*k)).collect()
    };
    assert_eq!(allowed("https://a.example", true), kinds, "the default");
    assert_eq!(
        allowed("https://a.example", false),
        [ProxyKind::Isp, ProxyKind::Rotating]
    );
    for origin in [
        "http://127.0.0.1:8080",
        "http://fixtures",
        "http://[fe80::1]",
    ] {
        for use_local in [true, false] {
            assert_eq!(allowed(origin, use_local), [ProxyKind::Local], "{origin}");
        }
    }
}

/// A healthy seed as a candidate, with no use and no mark on the site.
fn candidate(state: ProxyState) -> ProxyCandidate {
    ProxyCandidate {
        state,
        usage: SeedUsage::default(),
        marks: SiteMarks::default(),
    }
}

#[test]
fn a_candidates_exit_is_its_seed_as_its_check_placed_it() {
    let probe = Probe {
        latency_ms: 40,
        exit_ip: None,
        place: Some(berlin()),
    };
    let local = ProxyState::new(ProxySeed::local()).checked(Ok(probe), 1_000);
    let c = candidate(local);
    assert_eq!(
        (c.kind(), c.state.seed.market.as_deref()),
        (ProxyKind::Local, None)
    );
    assert_eq!(c.country(), Some("DE"), "the measured country");
    assert_eq!((c.speed_ms(), c.streak()), (40, 1_000));
    let step = c.bind("t", 1).proxy;
    assert_eq!((step.market, step.place), (None, Some(berlin())));
    let rot = ProxySeed {
        id: "r".into(),
        kind: ProxyKind::Rotating,
        url: Some("http://u-{session}:p@gw:1".into()),
        market: Some("US".into()),
        sticky_ms: Some(600_000),
        group: None,
    };
    let probe = Probe {
        latency_ms: 90,
        exit_ip: None,
        place: Some(berlin()),
    };
    let c = candidate(ProxyState::new(rot).checked(Ok(probe), 5));
    assert_eq!(c.country(), Some("DE"), "the measured country alone");
    let step = c.bind("t1", 5).proxy;
    assert_eq!(
        (step.market.as_deref(), step.place),
        (Some("US"), Some(berlin())),
        "both reach the scraper, which weighs them"
    );
    assert_eq!(step.sticky_ms, Some(600_000));
    assert_eq!(step.url.as_deref(), Some("http://u-t1:p@gw:1"));
}

#[test]
fn an_exit_serves_the_country_its_check_placed_it_in_if_the_site_may_use_it() {
    let placed = |id: &str, kind, country: Option<&str>| {
        let probe = Probe {
            latency_ms: 10,
            exit_ip: None,
            place: country.map(|c| ExitPlace {
                country: Some(c.into()),
                ..berlin()
            }),
        };
        let seed = ProxySeed {
            id: id.into(),
            kind,
            url: (kind != ProxyKind::Local).then(|| "http://u:p@gw:1".into()),
            market: Some("FR".into()),
            sticky_ms: None,
            group: None,
        };
        ProxyState::new(seed).checked(Ok(probe), 1)
    };
    let healthy = [
        placed("local", ProxyKind::Local, Some("DE")),
        placed("isp", ProxyKind::Isp, Some("CA")),
        placed("unplaced", ProxyKind::Isp, None),
    ];
    let on = |exits: Exits, country: &str| serves(ProxyPool::serving(&healthy, exits), country);
    let any = Exits::to("https://a.example", true);
    assert!(on(any, "DE") && on(any, "ca"));
    assert!(
        !on(any, "FR"),
        "the operator's market is not where it comes out"
    );
    assert!(!on(any, "US"));
    let proxies = Exits::to("https://a.example", false);
    assert!(!on(proxies, "DE"), "the local seed may not carry the site");
    assert!(on(proxies, "CA"));
    let mut down = healthy[1].clone();
    down.healthy = false;
    assert!(
        !serves(ProxyPool::serving(&[down], any), "CA"),
        "not healthy"
    );
}

#[tokio::test(start_paused = true)]
async fn a_seed_is_counted_on_the_site_whatever_the_page_template() {
    let now = 1_000_000;
    let clock = Clock::simulated(now);
    let seed = ProxySeed {
        id: "isp".into(),
        kind: ProxyKind::Isp,
        url: Some("http://u:p@gw:1".into()),
        market: None,
        sticky_ms: None,
        group: None,
    };
    let probe = Probe {
        latency_ms: 10,
        exit_ip: None,
        place: None,
    };
    let state = ProxyState::new(seed).checked(Ok(probe), 1);
    let used = candidate(state.clone()).bind("t", now).proxy;
    let store = Arc::new(MemoryProxyStore::new(clock).with(state));
    let pool = ProxyPool::new(
        store,
        clock,
        ChoiceConfig::default(),
        &SiteHoldings::of(1 << 20),
    );
    let thread = SiteKeys {
        origin: "https://forum.example".into(),
        template: Some("tpl_thread".into()),
    };
    let listing = SiteKeys {
        template: Some("tpl_listing".into()),
        ..thread.clone()
    };
    pool.record_use(&used, &thread, now).await.unwrap();
    let seen = pool.candidates(&listing, now).await.unwrap();
    assert_eq!(
        (seen.len(), seen[0].usage.used, seen[0].usage.group_used),
        (1, 1, 1),
        "a use on one template of the site is a use on the site"
    );
}
