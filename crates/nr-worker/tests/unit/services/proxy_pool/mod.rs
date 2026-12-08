//! Which writes of a seed are checked at once.

use nr_shared::model::ProxyKind;

use super::*;

fn written(state: Option<ProxyState>) -> SeedWritten {
    SeedWritten {
        id: "local".into(),
        state: state.map(Box::new),
    }
}

#[test]
fn a_follower_hears_each_seed_written_unchecked_and_when_its_subscription_is_in_place() {
    let new = ProxyState::new(ProxySeed::local());
    let heard = unchecked_heard;
    assert_eq!(
        heard(Heard::Change(written(Some(new.clone())))),
        Some(Unchecked::Written("local".into()))
    );
    let checked = new.checked(Err("no answer".into()), 1_000);
    assert_eq!(heard(Heard::Change(written(Some(checked)))), None);
    assert_eq!(heard(Heard::Subscribed), Some(Unchecked::Subscribed));
    assert_eq!(heard(Heard::Lost), None);
}

#[tokio::test]
async fn seeds_written_before_the_follower_are_found_once_it_is_subscribed() {
    // A fresh stack's seed file is loaded as the worker starts, before its upkeep follows the
    // seeds: no follower hears those writes, so its subscription in place reads them afresh.
    let clock = Clock::simulated(1_764_417_600_000);
    let store = nr_testing::proxy_pool::MemoryProxyStore::new(clock)
        .with(ProxyState::new(seed("isp-1")))
        .with(ProxyState::new(seed("isp-2")).checked(passed(), 1_000))
        .with(ProxyState::new(ProxySeed::local()));
    let pool = ProxyPool {
        store: Arc::new(store),
        check_url: "https://check.example/json".into(),
        speed_url: "https://check.example/down".into(),
        checks: nr_testing::machine::places(1),
        clock,
    };
    let (tell, mut heard) = tokio::sync::mpsc::unbounded_channel();
    pool.follow_unchecked(CancellationToken::new(), move |one| {
        let _ = tell.send(one);
    });
    assert_eq!(heard.recv().await, Some(Unchecked::Subscribed));
    assert_eq!(
        pool.unchecked_now().await.unwrap(),
        ["isp-1".to_string(), "local".to_string()]
    );
}

#[test]
fn only_a_seed_written_unchecked_is_checked_at_once() {
    let new = ProxyState::new(ProxySeed::local());
    let id = unchecked;
    assert_eq!(id(written(Some(new.clone()))), Some("local".into()));
    let checked = new.checked(Err("no answer".into()), 1_000);
    assert_eq!(id(written(Some(checked))), None, "its check's own write");
    assert_eq!(id(written(None)), None, "deleted");
}

fn seed(id: &str) -> ProxySeed {
    ProxySeed {
        id: id.into(),
        kind: ProxyKind::Isp,
        url: Some(format!("http://{id}:1")),
        market: None,
        sticky_ms: None,
        group: None,
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "a check's result, as the round takes it"
)]
fn passed() -> Result<Probe, String> {
    Ok(Probe {
        latency_ms: 70,
        download: Ok(1_000),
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
        settle(probed),
        Settled::Unreached(vec![
            ("a".into(), "no answer: refused".into()),
            ("b".into(), "no answer: timed out".into()),
        ])
    );
}

#[test]
fn one_passed_check_keeps_every_check_of_the_round_with_its_reason() {
    let probed = vec![
        (
            seed("a"),
            failed("the check service answered 502 Bad Gateway"),
        ),
        (seed("b"), passed()),
        (seed("c"), failed("no answer: refused")),
    ];
    assert_eq!(settle(probed.clone()), Settled::Checked(probed));
}

#[test]
fn a_lone_seed_that_fails_is_not_condemned() {
    assert!(matches!(
        settle(vec![(seed("local"), failed("no answer"))]),
        Settled::Unreached(_)
    ));
    assert!(matches!(
        settle(vec![(seed("local"), passed())]),
        Settled::Checked(_)
    ));
}
