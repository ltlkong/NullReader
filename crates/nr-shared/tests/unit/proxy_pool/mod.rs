use super::*;
use crate::model::ProxyKind;

fn place(country: &str) -> ExitPlace {
    ExitPlace {
        country: Some(Country::parse(country).unwrap()),
        timezone: Some("America/New_York".into()),
        location: None,
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "a check's result, as `ProxyState::checked` takes it"
)]
fn probe(ms: u64) -> Result<Probe, String> {
    Ok(Probe {
        latency_ms: ms,
        download: Ok(1_000),
        exit_ip: Some("203.0.113.9".into()),
        place: Some(place("US")),
    })
}

#[test]
fn uptime_streak_follows_health() {
    let state = ProxyState::new(ProxySeed::local()).checked(probe(40), 1_000);
    assert!(state.healthy);
    assert_eq!(
        (state.up_at_ms, state.speed_ms, state.ok_checks),
        (Some(1_000), Some(40), 1)
    );
    assert_eq!(state.exit_place, Some(place("US")));
    assert_eq!(state.seed.market, None, "the seed stays as defined");

    let still_up = state.checked(probe(55), 2_000);
    assert_eq!(
        (still_up.up_at_ms, still_up.speed_ms),
        (Some(1_000), Some(55))
    );

    let down = still_up.checked(Err("no answer: refused".into()), 3_000);
    assert!(!down.healthy);
    assert_eq!(
        (down.up_at_ms, down.fail_checks, down.speed_ms),
        (None, 1, Some(55))
    );
    assert_eq!(
        (
            down.check_error.as_deref(),
            down.exit_ip.clone(),
            down.exit_place.clone()
        ),
        (Some("no answer: refused"), None, None),
        "a failed check keeps why, and measured nothing"
    );

    let recovered = down.checked(probe(60), 4_000);
    assert_eq!(recovered.up_at_ms, Some(4_000));
    assert_eq!(recovered.check_error, None);
}

/// 2026-12-08: the check measures the small reply and the download of a fixed body; the
/// download's time is the exit's speed, and a failed download is never taken from the reply's.
#[test]
fn a_check_keeps_its_downloads_time_beside_the_replys_and_why_a_download_failed() {
    let state = ProxyState::new(ProxySeed::local()).checked(probe(40), 1_000);
    assert_eq!(
        (state.speed_ms, state.download_ms, state.download_error.as_deref()),
        (Some(40), Some(1_000), None)
    );
    let failed = Probe {
        download: Err("the speed service answered 503".into()),
        ..probe(50).unwrap()
    };
    let unmeasured = state.checked(Ok(failed), 2_000);
    assert!(unmeasured.healthy, "the reply came: the seed is healthy");
    assert_eq!(
        (
            unmeasured.speed_ms,
            unmeasured.download_ms,
            unmeasured.download_error.as_deref()
        ),
        (Some(50), None, Some("the speed service answered 503")),
        "its speed not measured, with why"
    );
    let measured = unmeasured.checked(probe(45), 3_000);
    assert_eq!(
        (measured.download_ms, measured.download_error),
        (Some(1_000), None)
    );
}

#[test]
fn the_operators_market_and_the_measured_place_are_kept_apart() {
    let mut seed = ProxySeed::local();
    seed.market = Some(Country::from_static("DE"));
    let state = ProxyState::new(seed).checked(probe(10), 1);
    assert_eq!(state.seed.market.as_ref().map(Country::as_str), Some("DE"));
    assert_eq!(state.exit_place, Some(place("US")));
    let unplaced = Probe {
        latency_ms: 10,
        download: Ok(1_000),
        exit_ip: None,
        place: None,
    };
    let again = state.checked(Ok(unplaced), 2);
    assert_eq!(
        (again.exit_place, again.exit_ip),
        (None, None),
        "exactly what this check measured: a check that names no place and no IP leaves none"
    );
}

#[test]
fn a_seed_redefined_with_another_exit_drops_the_old_place() {
    let isp = |url: &str| ProxySeed {
        id: "isp-1".into(),
        kind: ProxyKind::Isp,
        url: Some(url.into()),
        ..ProxySeed::local()
    };
    let state = ProxyState::new(isp("http://a:1")).checked(probe(10), 1);
    let mut renamed = isp("http://a:1");
    renamed.market = Some(Country::from_static("US"));
    let same = state.clone().redefined(renamed);
    assert_eq!(
        (
            same.exit_place.clone(),
            same.healthy,
            same.seed.market.as_ref().map(Country::as_str)
        ),
        (Some(place("US")), true, Some("US")),
        "the same exit keeps what was measured of it"
    );
    let moved = state.redefined(isp("http://b:1"));
    assert_eq!(
        (
            moved.exit_place,
            moved.exit_ip,
            moved.healthy,
            moved.speed_ms,
            moved.checked_at_ms
        ),
        (None, None, false, None, None),
        "not checked yet: a worker checks it when it hears it"
    );
    assert_eq!(moved.ok_checks, 1, "the check counters stay");
}

/// A check is folded into the seed as stored when it is kept, never into what was probed: a seed
/// redefined or deleted while it was checked stays as written.
#[tokio::test(start_paused = true)]
async fn a_check_is_kept_only_while_the_seed_is_defined_as_probed() {
    use crate::time::Clock;

    let isp = |url: &str| ProxySeed {
        id: "isp-3".into(),
        kind: ProxyKind::Isp,
        url: Some(url.into()),
        market: None,
        sticky_ms: None,
        group: None,
    };
    let probed = isp("http://203.0.113.1:1");
    let store = MemoryProxyStore::new(Clock::simulated(0))
        .with(ProxyState::new(probed.clone()).checked(probe(40), 1_000));

    let kept = store.checked(&probed, probe(30), 2_000).await.unwrap();
    assert_eq!(
        kept.as_ref().map(|s| (s.ok_checks, s.speed_ms)),
        Some((2, Some(30)))
    );
    assert_eq!(store.stored("isp-3"), kept, "folded into what was stored");

    let moved = isp("http://203.0.113.2:1");
    store.put(&ProxyState::new(moved.clone())).await.unwrap();
    assert_eq!(
        store.checked(&probed, probe(30), 3_000).await.unwrap(),
        None
    );
    assert_eq!(
        store.stored("isp-3"),
        Some(ProxyState::new(moved)),
        "the redefinition stands"
    );

    assert!(store.delete("isp-3").await.unwrap());
    assert_eq!(
        store.checked(&probed, probe(30), 4_000).await.unwrap(),
        None
    );
    assert_eq!(store.stored("isp-3"), None, "not brought back");
}

/// Deleting a seed removes its own marks and says only those removed.
#[tokio::test(start_paused = true)]
async fn deleting_a_seed_says_only_the_marks_it_removed() {
    use crate::model::GroupKey;
    use crate::stores::{self, Heard};
    use crate::time::Clock;

    const SITE: &str = "https://a.example";
    let store = MemoryProxyStore::new(Clock::simulated(0))
        .with(ProxyState::new(ProxySeed::local()).checked(probe(40), 1_000));
    store.down("local", 1_000).await.unwrap();
    store
        .leave_out(&GroupKey::of("local", None), SITE, 1_000)
        .await
        .unwrap();
    store.slow("other", SITE, None, 1_000).await.unwrap();
    let (hear, mut said) = stores::changes();
    store.follow_marks(tokio_util::sync::CancellationToken::new(), hear);
    assert!(matches!(said.recv().await, Some(Heard::Subscribed)));

    assert!(store.delete("local").await.unwrap());
    let mut removed = Vec::new();
    while let Ok(heard) = said.try_recv() {
        match heard {
            Heard::Change(MarkChange::Removed { set, field }) => removed.push((set, field)),
            other => panic!("{other:?}"),
        }
    }
    removed.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    assert_eq!(
        removed,
        [
            (MarkSet::Down, "local".to_string()),
            (MarkSet::LeftOut(SITE.into()), "s:local".to_string()),
        ]
    );
    let marks = store.marks(&[MarkSet::Slowed(SITE.into())]).await.unwrap();
    assert!(marks[0].contains_key("other"), "another seed's stay");
}

/// A seed held up is so on every site, from 1 s doubling to a minute, and a pass on a site does not
/// forget it (2026-12-07: logic fix: its proxy's hangs on `CONNECT` were on most sites; the round 2
/// plan said on the site).
#[tokio::test(start_paused = true)]
async fn a_seed_held_up_is_so_everywhere_doubling_and_a_pass_keeps_it() {
    use crate::model::GroupKey;
    use crate::time::Clock;

    const SITE: &str = "https://a.example";
    let store = MemoryProxyStore::new(Clock::simulated(10_000));
    assert_eq!(store.held_up("isp-1", 1_000).await.unwrap(), FIRST_SLOW_MS);
    assert_eq!(
        store.held_up("isp-1", 1_500).await.unwrap(),
        0,
        "held up already"
    );
    assert_eq!(
        store.held_up("isp-1", 2_000).await.unwrap(),
        2 * FIRST_SLOW_MS,
        "doubled once it ended"
    );
    store.passed("isp-1", SITE, 1_900).await.unwrap();
    let group = GroupKey::of("isp-1", None);
    let marks = store
        .marks_of_seeds(&[("isp-1", &group)], 2_500)
        .await
        .unwrap();
    assert_eq!(marks[0].held_up_ends_at_ms, Some(4_000), "a pass keeps it");
    let held = store.marks(&[MarkSet::HeldUp]).await.unwrap();
    assert_eq!(held[0].get("isp-1"), Some(&4_000));
}

/// A group left out on a site is forgotten there, and said so, once; another site's mark stays
/// (2026-12-07).
#[tokio::test(start_paused = true)]
async fn a_group_left_out_is_forgotten_on_its_site_alone() {
    use crate::model::GroupKey;
    use crate::stores::{self, Heard};
    use crate::time::Clock;

    const SITE: &str = "https://a.example";
    const OTHER: &str = "https://b.example";
    let group = GroupKey::of("isp-1", Some("isp"));
    let store = MemoryProxyStore::new(Clock::simulated(0));
    store.leave_out(&group, SITE, 1_000).await.unwrap();
    store.leave_out(&group, OTHER, 1_000).await.unwrap();
    let (hear, mut said) = stores::changes();
    store.follow_marks(tokio_util::sync::CancellationToken::new(), hear);
    assert!(matches!(said.recv().await, Some(Heard::Subscribed)));

    assert!(store.forget_left_out(&group, SITE).await.unwrap());
    assert!(
        !store.forget_left_out(&group, SITE).await.unwrap(),
        "nothing left to forget"
    );
    let mut removed = Vec::new();
    while let Ok(heard) = said.try_recv() {
        match heard {
            Heard::Change(MarkChange::Removed { set, field }) => removed.push((set, field)),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        removed,
        [(MarkSet::LeftOut(SITE.into()), group.as_str().to_string())]
    );
    let marks = store
        .marks(&[
            MarkSet::LeftOut(SITE.into()),
            MarkSet::LeftOut(OTHER.into()),
        ])
        .await
        .unwrap();
    assert!(marks[0].is_empty());
    assert!(
        marks[1].contains_key(group.as_str()),
        "another site's stays"
    );
}
