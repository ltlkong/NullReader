use nr_shared::model::{ProxyKind, ProxySeed};

use super::*;

fn seed(id: &str) -> ProxyState {
    let seed = ProxySeed {
        id: id.into(),
        kind: ProxyKind::Isp,
        url: Some(format!("http://{id}:1")),
        market: None,
        sticky_ms: None,
        group: None,
    };
    let ok = Probe {
        latency_ms: 50,
        exit_ip: None,
        place: None,
    };
    ProxyState::new(seed).checked(Ok(ok), 1_000)
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "a check's result, as the round takes it"
)]
fn passed() -> Result<Probe, String> {
    Ok(Probe {
        latency_ms: 70,
        exit_ip: None,
        place: None,
    })
}

fn failed(why: &str) -> Result<Probe, String> {
    Err(why.into())
}

#[test]
fn a_round_where_every_check_failed_changes_nothing_and_says_why() {
    let probed = vec![
        (seed("a"), failed("no answer: refused")),
        (seed("b"), failed("no answer: timed out")),
    ];
    assert_eq!(
        settle(probed, 2_000),
        Settled::Unreached(vec![
            ("a".into(), "no answer: refused".into()),
            ("b".into(), "no answer: timed out".into()),
        ])
    );
}

#[test]
fn one_passed_check_makes_the_others_failures_count_with_their_reason() {
    let probed = vec![
        (
            seed("a"),
            failed("the check service answered 502 Bad Gateway"),
        ),
        (seed("b"), passed()),
        (seed("c"), failed("no answer: refused")),
    ];
    let Settled::Checked(states) = settle(probed, 2_000) else {
        panic!("a check passed");
    };
    let health: Vec<_> = states
        .iter()
        .map(|s| {
            (
                s.seed.id.as_str(),
                s.healthy,
                s.fail_checks,
                s.checked_at_ms,
                s.check_error.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        health,
        [
            (
                "a",
                false,
                1,
                Some(2_000),
                Some("the check service answered 502 Bad Gateway")
            ),
            ("b", true, 0, Some(2_000), None),
            ("c", false, 1, Some(2_000), Some("no answer: refused")),
        ]
    );
    assert_eq!(states[1].up_at_ms, Some(1_000), "streak kept");
}

#[test]
fn a_lone_seed_that_fails_is_not_condemned() {
    assert!(matches!(
        settle(vec![(seed("local"), failed("no answer"))], 2_000),
        Settled::Unreached(_)
    ));
    let Settled::Checked(states) = settle(vec![(seed("local"), passed())], 2_000) else {
        panic!("it passed");
    };
    assert!(states[0].healthy);
}
