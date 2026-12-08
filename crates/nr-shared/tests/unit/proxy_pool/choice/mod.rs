use crate::model::{ExitPlace, GeoPoint, ProxyKind, ProxySeed, SiteToken};
use crate::proxy_pool::{MemoryProxyStore, Probe, SeedUsage, SiteMarks};

use super::*;

fn berlin() -> ExitPlace {
    ExitPlace {
        country: Some(Country::from_static("DE")),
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
        pace: 1.0,
    }
}

#[test]
fn a_candidates_exit_is_its_seed_as_its_check_placed_it() {
    let probe = Probe {
        latency_ms: 40,
        download: Ok(500),
        exit_ip: None,
        place: Some(berlin()),
    };
    let local = ProxyState::new(ProxySeed::local()).checked(Ok(probe), 1_000);
    let c = candidate(local);
    assert_eq!(
        (c.kind(), c.state.seed.market.as_ref().map(Country::as_str)),
        (ProxyKind::Local, None)
    );
    assert_eq!(
        c.country(),
        Some(Country::from_static("DE")),
        "the measured country"
    );
    assert_eq!(c.streak(), 1_000);
    let step = c.state.exit(None);
    assert_eq!((step.market, step.place), (None, Some(berlin())));
    let rot = ProxySeed {
        id: "r".into(),
        kind: ProxyKind::Rotating,
        url: Some("http://u-{session}:p@gw:1".into()),
        market: Some(Country::from_static("US")),
        sticky_ms: Some(600_000),
        group: None,
    };
    let probe = Probe {
        latency_ms: 90,
        download: Ok(500),
        exit_ip: None,
        place: Some(berlin()),
    };
    let c = candidate(ProxyState::new(rot).checked(Ok(probe), 5));
    assert_eq!(
        c.country(),
        Some(Country::from_static("DE")),
        "the measured country alone"
    );
    let token = SiteToken {
        token: "t1".into(),
        given_at_ms: 5,
    };
    let step = c.state.exit(Some(token.clone()));
    assert_eq!(
        (
            step.market.as_ref().map(Country::as_str),
            step.place.clone()
        ),
        (Some("US"), Some(berlin())),
        "both reach the scraper, which weighs them"
    );
    assert_eq!(step.sticky_ms, Some(600_000));
    assert_eq!(step.url.as_deref(), Some("http://u-t1:p@gw:1"));
    assert_eq!(step.token, Some(token), "it goes out with the site's token");
    assert_eq!(
        step.expires_at_ms(),
        Some(600_005),
        "its window runs from the token's giving"
    );
}

/// Every new use of a rotating seed on a site takes one of the site's tokens (routes.md, **A
/// site's token on a rotating seed**): one address while it lives and is under both limits,
/// another site its own, and one more when the site's would end before the use. Any other seed
/// goes out through its own address.
#[tokio::test]
async fn a_rotating_seed_is_bound_through_a_sites_token_and_any_other_through_its_address() {
    let clock = Clock::simulated(1_000_000);
    let rot = ProxyState::new(ProxySeed {
        id: "rot".into(),
        kind: ProxyKind::Rotating,
        url: Some("http://u-{session}:p@gw:1".into()),
        market: None,
        sticky_ms: Some(600_000),
        group: None,
    });
    let isp = ProxyState::new(ProxySeed {
        id: "isp".into(),
        kind: ProxyKind::Isp,
        url: Some("http://u:p@isp:1".into()),
        market: None,
        sticky_ms: None,
        group: None,
    });
    let store = Arc::new(MemoryProxyStore::new(clock));
    let pool = ProxyPool::new(
        store,
        clock,
        ChoiceConfig::default(),
        &SiteHoldings::of(1 << 20),
    );
    let (a, b) = ("https://a.example", "https://b.example");
    let (rot, isp) = (candidate(rot), candidate(isp));
    let now = 1_000_000;

    let first = pool.bind(&rot, a, now + 30_000, &[], now).await.unwrap();
    let given = first
        .token
        .clone()
        .expect("a rotating seed's exit carries a token");
    assert_eq!(given.given_at_ms, now);
    assert!(given.token.chars().all(|c| c.is_ascii_alphanumeric()));
    assert_eq!(
        first.url.as_deref(),
        Some(format!("http://u-{}:p@gw:1", given.token).as_str())
    );
    let again = pool
        .bind(&rot, a, now + 90_000, &[], now + 60_000)
        .await
        .unwrap();
    assert_eq!(again, first, "the next use shows the site the same address");
    let elsewhere = pool.bind(&rot, b, now + 30_000, &[], now).await.unwrap();
    assert_ne!(elsewhere.token, first.token, "another site has its own");

    // A use that would outlast the token's window is given one more; the first stays the site's.
    let late = now + 590_000;
    let longer = pool.bind(&rot, a, late + 30_000, &[], late).await.unwrap();
    let token = longer.token.clone().unwrap();
    assert_ne!(Some(&token), first.token.as_ref());
    assert_eq!(token.given_at_ms, late);
    let tokens = pool.site_tokens(a).await.unwrap();
    assert!(tokens.shows(&first) && tokens.shows(&longer));
    assert_eq!(tokens.0.len(), 2);

    let through_isp = pool.bind(&isp, a, now + 30_000, &[], now).await.unwrap();
    assert_eq!(
        (through_isp.token, through_isp.url.as_deref()),
        (None, Some("http://u:p@isp:1"))
    );
}

/// The two limits count a rotating seed by its token, its one address: the seed's usage on a site
/// is that of the token a use would take, so a token at the site's limit leaves the seed under it,
/// and the next use is given one more token.
#[tokio::test(start_paused = true)]
async fn a_rotating_seeds_usage_on_a_site_is_the_token_a_use_would_take() {
    let now = 1_000_000;
    let clock = Clock::simulated(now);
    let probe = Probe {
        latency_ms: 10,
        download: Ok(500),
        exit_ip: None,
        place: None,
    };
    let state = ProxyState::new(ProxySeed {
        id: "rot".into(),
        kind: ProxyKind::Rotating,
        url: Some("http://u-{session}:p@gw:1".into()),
        market: None,
        sticky_ms: Some(600_000),
        group: None,
    })
    .checked(Ok(probe), 1);
    let store = Arc::new(MemoryProxyStore::new(clock).with(state));
    let pool = ProxyPool::new(
        store,
        clock,
        ChoiceConfig::default(),
        &SiteHoldings::of(1 << 20),
    );
    let site = SiteKeys {
        origin: "https://a.example".into(),
        template: None,
    };
    let rot = pool.candidates(&site, now).await.unwrap().remove(0);
    let first = pool
        .bind(&rot, &site.origin, now + 30_000, &[], now)
        .await
        .unwrap();
    pool.record_use(&first, &site, now).await.unwrap();
    let seen = pool.candidates(&site, now).await.unwrap();
    assert_eq!(seen[0].usage.used, 1, "its token's use");

    pool.record_use(&first, &site, now).await.unwrap();
    let seen = pool.candidates(&site, now).await.unwrap();
    assert_eq!(
        seen[0].usage.used, 0,
        "its token is at the site's limit: a use would be given another"
    );
    let next = pool
        .bind(&seen[0], &site.origin, now + 30_000, &[], now)
        .await
        .unwrap();
    assert_ne!(next.token, first.token);
}

#[test]
fn an_exit_serves_the_country_its_check_placed_it_in_if_the_site_may_use_it() {
    let placed = |id: &str, kind, country: Option<&str>| {
        let probe = Probe {
            latency_ms: 10,
            download: Ok(500),
            exit_ip: None,
            place: country.map(|c| ExitPlace {
                country: Some(Country::parse(c).unwrap()),
                ..berlin()
            }),
        };
        let seed = ProxySeed {
            id: id.into(),
            kind,
            url: (kind != ProxyKind::Local).then(|| "http://u:p@gw:1".into()),
            market: Some(Country::from_static("FR")),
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
    let on = |exits: Exits, country: &str| {
        serves(
            ProxyPool::serving(&healthy, exits),
            Country::parse(country).unwrap(),
        )
    };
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
        !serves(ProxyPool::serving(&[down], any), Country::from_static("CA")),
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
        download: Ok(500),
        exit_ip: None,
        place: None,
    };
    let state = ProxyState::new(seed).checked(Ok(probe), 1);
    let used = state.exit(None);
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

/// 2026-12-08: an exit's pace is its speed over the median of every healthy seed's, those
/// the site may not use included; the fastest first.
#[tokio::test(start_paused = true)]
async fn candidates_go_fastest_first_each_at_its_speed_over_the_healthy_seeds_median() {
    let now = 1_000_000;
    let clock = Clock::simulated(now);
    let checked = |id: &str, kind, download: Result<u64, String>| {
        let seed = ProxySeed {
            id: id.into(),
            kind,
            url: (kind != ProxyKind::Local).then(|| format!("http://u:p@{id}:1")),
            market: None,
            sticky_ms: None,
            group: None,
        };
        let probe = Probe {
            latency_ms: 10,
            download,
            exit_ip: None,
            place: None,
        };
        ProxyState::new(seed).checked(Ok(probe), 1)
    };
    let store = MemoryProxyStore::new(clock)
        .with(checked("slow", ProxyKind::Isp, Ok(3_000)))
        .with(checked("fast", ProxyKind::Isp, Ok(500)))
        .with(checked("mid", ProxyKind::Isp, Ok(1_000)))
        .with(checked("local", ProxyKind::Local, Ok(100)))
        .with(checked("unmeasured", ProxyKind::Isp, Err("no body".into())));
    let pool = ProxyPool::new(
        Arc::new(store),
        clock,
        ChoiceConfig {
            use_local: false,
            ..ChoiceConfig::default()
        },
        &SiteHoldings::of(1 << 20),
    );
    let site = SiteKeys {
        origin: "https://a.example".into(),
        template: None,
    };
    let seen = pool.candidates(&site, now).await.unwrap();
    let paces: Vec<(&str, f64)> = seen.iter().map(|c| (c.id(), c.pace)).collect();
    // The median of 100, 500, 1000 and 3000 ms: 750 ms, the local seed's counted too.
    assert_eq!(
        paces,
        [
            ("fast", 500.0 / 750.0),
            ("mid", 1_000.0 / 750.0),
            ("slow", 3_000.0 / 750.0),
            ("unmeasured", 1.0),
        ],
        "a seed whose speed is not measured goes last, at the median"
    );
}
