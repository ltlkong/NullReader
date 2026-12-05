use super::*;
use crate::model::ProxyKind;

fn place(country: &str) -> ExitPlace {
    ExitPlace {
        country: Some(country.into()),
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

#[test]
fn the_operators_market_and_the_measured_place_are_kept_apart() {
    let mut seed = ProxySeed::local();
    seed.market = Some("DE".into());
    let state = ProxyState::new(seed).checked(probe(10), 1);
    assert_eq!(state.seed.market.as_deref(), Some("DE"));
    assert_eq!(state.exit_place, Some(place("US")));
    let unplaced = Probe {
        latency_ms: 10,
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
    renamed.market = Some("US".into());
    let same = state.clone().redefined(renamed);
    assert_eq!(
        (
            same.exit_place.clone(),
            same.healthy,
            same.seed.market.as_deref()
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
