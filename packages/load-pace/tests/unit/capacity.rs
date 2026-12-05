use std::time::Duration;

use tokio_metrics::TaskMonitor;

use super::*;
use crate::curve::{Pace, Sample};

/// A capacity starting at `at`, moved by hand.
fn capacity(at: usize, ceiling: Option<usize>) -> Capacity {
    Capacity::new(Pace::starting(at, ceiling), TaskMonitor::new())
}

/// A second in which nothing ran late.
fn calm() -> Sample {
    Sample::default()
}

/// A second in which work ran `ms` late, nothing before it.
fn late(ms: u64) -> Sample {
    Sample {
        late: Duration::from_millis(ms),
        ..Sample::default()
    }
}

/// A second in which memory was short: the whole fall.
fn short() -> Sample {
    Sample {
        memory_free: Some(0.05),
        ..Sample::default()
    }
}

#[tokio::test(start_paused = true)]
async fn it_starts_with_as_many_places_as_its_value() {
    let c = capacity(10, None);
    assert_eq!((c.current(), c.free()), (10, 10));
    let _a = c.place().await;
    assert_eq!((c.current(), c.free()), (10, 9));
}

#[tokio::test(start_paused = true)]
async fn an_idle_capacity_does_not_grow() {
    let c = capacity(10, None);
    c.shared().apply(&calm());
    assert_eq!((c.current(), c.free()), (10, 10));
}

#[tokio::test(start_paused = true)]
async fn a_capacity_used_whole_in_its_second_grows_and_adds_places() {
    let c = capacity(10, None);
    let mut held = Vec::new();
    for _ in 0..10 {
        held.push(c.place().await);
    }
    // Given back before the second ends: the peak still counts.
    held.clear();
    let mut told = c.changes();
    c.shared().apply(&calm());
    assert_eq!((c.current(), c.free()), (20, 20));
    assert!(told.has_changed().unwrap(), "the change is told");
    assert_eq!(*told.borrow_and_update(), 20);
}

#[tokio::test(start_paused = true)]
async fn places_held_when_it_shrinks_are_withheld_as_they_are_given_back() {
    let c = capacity(10, None);
    let mut held = Vec::new();
    for _ in 0..10 {
        held.push(c.place().await);
    }
    c.shared().apply(&short());
    assert_eq!((c.current(), c.free()), (9, 0));
    held.pop();
    assert_eq!(c.free(), 0, "the first given back is taken out");
    held.pop();
    assert_eq!(c.free(), 1, "the next is free again");
}

#[tokio::test(start_paused = true)]
async fn a_shrink_takes_free_places_at_once() {
    let c = capacity(10, None);
    let _a = c.place().await;
    c.shared().apply(&short());
    assert_eq!((c.current(), c.free()), (9, 8));
}

#[tokio::test(start_paused = true)]
async fn a_growth_pays_what_is_owed_first() {
    let c = capacity(10, None);
    let mut held = Vec::new();
    for _ in 0..10 {
        held.push(c.place().await);
    }
    c.shared().apply(&short());
    assert_eq!((c.current(), c.free()), (9, 0));
    c.shared().apply(&late(30));
    // 30 ms late, 16% more: 9 × 1.16 → 10.4, 10 again, the place owed paid and none added.
    assert_eq!((c.current(), c.free()), (10, 0));
    held.pop();
    assert_eq!(c.free(), 1, "nothing is owed any more");
}

#[tokio::test(start_paused = true)]
async fn work_waits_for_a_place_until_one_is_added() {
    let c = capacity(1, None);
    let held = c.place().await;
    let waiting = {
        let c = c.clone();
        tokio::spawn(async move { c.place().await })
    };
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished());
    // Used whole: 1 → 1.1, then 1.21, 1.33, 1.46, 1.61: 2 at the fifth.
    for _ in 0..5 {
        c.shared().apply(&calm());
    }
    assert_eq!(c.current(), 2);
    let _second = tokio::time::timeout(Duration::from_secs(1), waiting)
        .await
        .expect("a place was added")
        .unwrap();
    drop(held);
}

#[tokio::test(start_paused = true)]
async fn it_never_grows_past_its_ceiling() {
    let c = capacity(16, Some(4));
    assert_eq!((c.current(), c.free(), c.ceiling()), (4, 4, Some(4)));
    let mut held = Vec::new();
    for _ in 0..4 {
        held.push(c.place().await);
    }
    c.shared().apply(&calm());
    assert_eq!(c.current(), 4);
}
