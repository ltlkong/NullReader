use super::*;
use crate::services::storage::memory::{artifact, fixture, holds};

/// 2026-11-30 12:00 UTC: bundles are kept at most seven days; bodies fifteen days after storage.
const NOW: u64 = 1_796_040_000_000;

#[tokio::test]
async fn the_days_past_keeping_go_and_nothing_else() {
    assert_eq!(time::day_name(time::day_of(NOW)), "20261130");
    let fx = fixture(&["l1", "l2"], true);
    let bundle = |day: &str, name: &str| format!("s/{day}/{name}.json.zst");
    let body = |day: &str, name: &str| format!("r/{day}/{name}");
    let old = [
        bundle("20261121", "a"),
        bundle("20261121", "b"),
        bundle("20260101", "c"),
        body("20261114", "a"),
        body("20261114", "b"),
        body("20260101", "c"),
    ];
    let kept = [
        bundle("20261122", "d"),
        bundle("20261130", "e"),
        body("20261115", "d"),
        body("20261130", "e"),
        artifact(nr_shared::time::Clock::Wall.new_id(), 1),
        "a/20260101/00000000-0000-0000-0000-000000000001/0/text-a.txt".to_string(),
    ];
    let mut stores = Vec::new();
    for key in old.iter().chain(&kept) {
        stores.push((key.clone(), fx.put(key, "x").await));
    }
    assert_eq!(clean_up(&fx.storage, NOW).await.unwrap(), 6);
    for (key, store) in &stores[..6] {
        assert!(!holds(fx.local(store), key).await, "{key} is past keeping");
    }
    for (key, store) in &stores[6..] {
        assert!(holds(fx.local(store), key).await, "{key} may still be kept");
    }
    assert_eq!(clean_up(&fx.storage, NOW).await.unwrap(), 0, "nothing left");
}

#[test]
fn the_clean_up_comes_at_each_new_day_the_proxy_check_every_round_and_a_new_seed_once() {
    assert_eq!(Due::CleanUp.next(NOW), Some(NOW + 12 * 3_600_000));
    assert_eq!(
        Due::ProxyCheck.next(NOW),
        Some(NOW + 30 * 60_000),
        "every 30 minutes (owner, 2026-12-08)"
    );
    let new = Due::NewSeed { id: "isp-1".into() };
    assert_eq!(new.next(NOW), None);
    let gone = Due::ExitGone {
        seed: "isp-1".into(),
    };
    assert_eq!(gone.next(NOW), None);
}

#[test]
fn a_drop_of_a_gone_exits_sessions_is_an_entry_of_its_own_and_tried_until_done() {
    // A store not reached is tried again by the runner until it is done.
    let failed: Failed = nr_shared::stores::BusError::Unreached("connection refused".into()).into();
    assert!(matches!(failed, Failed::Unreached(_)));
    assert_eq!(
        serde_json::to_string(&Due::ExitGone {
            seed: "isp-1".into()
        })
        .unwrap(),
        r#"{"exit_gone":{"seed":"isp-1"}}"#
    );
}
