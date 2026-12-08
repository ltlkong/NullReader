use super::*;
use crate::model::ProxySeed;
use crate::proxy_pool::Probe;

/// A seed checked healthy, its download measured in `download` (none: not measured).
fn checked(id: &str, download: Option<u64>) -> ProxyState {
    let seed = ProxySeed {
        id: id.into(),
        ..ProxySeed::local()
    };
    let probe = Probe {
        latency_ms: 10,
        download: download.ok_or_else(|| "no body".to_string()),
        exit_ip: None,
        place: None,
    };
    ProxyState::new(seed).checked(Ok(probe), 1)
}

#[test]
fn the_median_speed_is_of_the_healthy_seeds_measured() {
    assert_eq!(median_speed_ms(&[]), None);
    assert_eq!(median_speed_ms(&[checked("a", None)]), None, "none measured");
    let odd = [
        checked("a", Some(3_000)),
        checked("b", Some(500)),
        checked("c", None),
        checked("d", Some(1_000)),
    ];
    assert_eq!(median_speed_ms(&odd), Some(1_000.0));
    let mut down = checked("e", Some(100));
    down.healthy = false;
    let even = [
        checked("a", Some(3_000)),
        checked("b", Some(500)),
        checked("d", Some(1_000)),
        checked("f", Some(200)),
        down,
    ];
    assert_eq!(median_speed_ms(&even), Some(750.0), "not the unhealthy one");
}

#[test]
fn an_exits_pace_is_its_speed_over_the_median_and_the_median_when_not_measured() {
    assert_eq!(pace(Some(3_000), Some(1_000.0)), 3.0);
    assert_eq!(pace(Some(500), Some(1_000.0)), 0.5);
    assert_eq!(pace(None, Some(1_000.0)), 1.0, "its speed not measured");
    assert_eq!(pace(Some(500), None), 1.0, "no seed measured");
}
