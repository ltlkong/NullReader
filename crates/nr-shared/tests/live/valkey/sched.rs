//! Against a real Valkey: `NR_SCHED_SMOKE_VALKEY=redis://valkey:6379/15 cargo test -p nr-shared -- --ignored valkey::sched`.

use std::sync::Arc;

use super::*;
use crate::stores::Heard;

/// Up to `limit` entries of `queue` due at `now_ms`, taken out, each read as a `T`.
async fn taken<T: serde::de::DeserializeOwned>(
    queue: &dyn TimetableStore,
    now_ms: u64,
    limit: usize,
) -> Vec<T> {
    queue
        .take_due(now_ms, limit, None)
        .await
        .unwrap()
        .iter()
        .map(|entry| serde_json::from_str(entry).unwrap())
        .collect()
}

/// The timetable `name`, emptied, and its key.
async fn fresh(name: &'static str) -> (Kv, String, Arc<dyn TimetableStore>) {
    let url = std::env::var("NR_SCHED_SMOKE_VALKEY").expect("NR_SCHED_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    let key = keys::timetable(name);
    let _: () = kv.conn().del(&key).await.unwrap();
    let queue: Arc<dyn TimetableStore> = Arc::new(ValkeyTimetableStore::new(kv.clone(), name));
    (kv, key, queue)
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SCHED_SMOKE_VALKEY"]
async fn an_item_missing_is_added_once_and_one_present_is_left() {
    let (kv, key, queue) = fresh("smoke").await;

    queue.schedule(&"kept", 50).await.unwrap();
    assert!(!queue.schedule_missing(&"kept", 10).await.unwrap());
    // Two adders at once: one adds, the other finds it there.
    let (a, b) = tokio::join!(
        queue.schedule_missing(&"lost", 20),
        queue.schedule_missing(&"lost", 20)
    );
    assert_eq!(
        [a.unwrap(), b.unwrap()]
            .iter()
            .filter(|added| **added)
            .count(),
        1
    );
    let scored: Vec<(String, u64)> = kv.conn().zrange_withscores(&key, 0, -1).await.unwrap();
    assert_eq!(
        scored,
        vec![("\"lost\"".to_string(), 20), ("\"kept\"".to_string(), 50)],
        "the present one keeps its time, nothing is doubled"
    );
    assert_eq!(queue.earliest().await.unwrap(), Some(20));
    let due: Vec<String> = taken(queue.as_ref(), 30, 10).await;
    assert_eq!(due, vec!["lost".to_string()]);
    assert_eq!(queue.earliest().await.unwrap(), Some(50));
    let _: () = kv.conn().del(&key).await.unwrap();
    assert_eq!(queue.earliest().await.unwrap(), None);
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SCHED_SMOKE_VALKEY"]
async fn only_what_is_due_is_popped_in_order_up_to_the_limit_and_only_once() {
    let (kv, key, queue) = fresh("smoke:pop").await;
    for (item, due) in [("c", 30), ("a", 10), ("late", 500), ("b", 20)] {
        queue.schedule(&item, due).await.unwrap();
    }

    let none: Vec<String> = taken(queue.as_ref(), 9, 10).await;
    assert!(none.is_empty(), "nothing is due yet");
    let first: Vec<String> = taken(queue.as_ref(), 100, 2).await;
    assert_eq!(first, ["a", "b"], "earliest first, at most the limit");
    let rest: Vec<String> = taken(queue.as_ref(), 100, 10).await;
    assert_eq!(rest, ["c"], "what was popped is gone; the future stays");
    let left: Vec<(String, u64)> = kv.conn().zrange_withscores(&key, 0, -1).await.unwrap();
    assert_eq!(left, vec![("\"late\"".to_string(), 500)]);
    let _: () = kv.conn().del(&key).await.unwrap();
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SCHED_SMOKE_VALKEY"]
async fn pollers_popping_together_each_get_an_item_once() {
    let (kv, key, queue) = fresh("smoke:race").await;
    for n in 0..30u64 {
        queue.schedule(&n, n).await.unwrap();
    }
    let polls = futures::future::join_all((0..6).map(|_| taken::<u64>(queue.as_ref(), 1_000, 10)));
    let mut all: Vec<u64> = polls.await.into_iter().flatten().collect();
    all.sort_unstable();
    assert_eq!(all, (0..30).collect::<Vec<_>>(), "none twice, none lost");
    let _: () = kv.conn().del(&key).await.unwrap();
}

/// An entry added that is the earliest is announced with its time.
#[tokio::test]
#[ignore = "needs Valkey: set NR_SCHED_SMOKE_VALKEY"]
async fn the_time_of_an_entry_added_that_is_the_earliest_is_announced() {
    let (kv, key, queue) = fresh("smoke:announced").await;
    let shutdown = tokio_util::sync::CancellationToken::new();
    let (hear, mut heard) = crate::stores::changes();
    queue.follow(shutdown.clone(), hear);
    assert_eq!(heard.recv().await, Some(Heard::Subscribed));
    queue.schedule(&"a", 40).await.unwrap();
    queue.schedule(&"late", 60).await.unwrap();
    assert!(!queue.schedule_missing(&"a", 10).await.unwrap());
    assert!(queue.schedule_missing(&"b", 20).await.unwrap());
    assert!(queue.schedule_missing(&"c", 30).await.unwrap());
    queue.schedule(&"late", 5).await.unwrap();
    // In order, and nothing for the entries behind the earliest.
    assert_eq!(heard.recv().await, Some(Heard::Change(40)));
    assert_eq!(heard.recv().await, Some(Heard::Change(20)));
    assert_eq!(heard.recv().await, Some(Heard::Change(5)));
    assert!(heard.try_recv().is_err());
    shutdown.cancel();
    let _: () = kv.conn().del(&key).await.unwrap();
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SCHED_SMOKE_VALKEY"]
async fn scheduling_again_moves_an_item_and_remove_takes_it_out() {
    let (kv, key, queue) = fresh("smoke:move").await;
    queue.schedule(&"x", 10).await.unwrap();
    queue.schedule(&"x", 40).await.unwrap();
    queue.schedule(&"y", 20).await.unwrap();
    let count: usize = kv.conn().zcard(&key).await.unwrap();
    assert_eq!(count, 2, "moved, not duplicated");
    let early: Vec<String> = taken(queue.as_ref(), 30, 10).await;
    assert_eq!(early, ["y"], "x no longer due at its first time");

    queue.remove(&"x").await.unwrap();
    queue.remove(&"never-scheduled").await.unwrap();
    let none: Vec<String> = taken(queue.as_ref(), 1_000, 10).await;
    assert!(none.is_empty());
    let _: () = kv.conn().del(&key).await.unwrap();
}
