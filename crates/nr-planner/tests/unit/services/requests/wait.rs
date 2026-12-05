use nr_shared::model::{TaskId, TaskResult};
use tokio::time::Instant;
use uuid::Uuid;

use super::*;
use crate::services::requests::waiters::Waiters;

fn result(id: TaskId) -> TaskResult {
    TaskResult::Success {
        task_id: id,
        artifacts: vec![],
        scraper: None,
        total_ms: 1,
        pages: Vec::new(),
        not_made: Vec::new(),
    }
}

#[test]
fn budget_is_remaining_time_plus_grace() {
    let grace = Duration::from_secs(2);
    assert_eq!(budget(10_000, 4_000, grace), Duration::from_millis(8_000));
    // Deadline already passed: grace only.
    assert_eq!(budget(4_000, 10_000, grace), grace);
}

#[tokio::test(start_paused = true)]
async fn completion_message_answers_mid_wait() {
    let waiters = Waiters::new();
    let id = Uuid::now_v7();
    let waiter = waiters.register(id);
    let publisher = {
        let waiters = waiters.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1_500)).await;
            waiters.complete(result(id))
        })
    };
    let start = Instant::now();
    assert!(waiter.wait(Duration::from_secs(30)).await.is_some());
    assert_eq!(start.elapsed(), Duration::from_millis(1_500));
    assert!(publisher.await.unwrap());
}

#[tokio::test(start_paused = true)]
async fn wait_ends_exactly_at_the_budget() {
    let waiters = Waiters::new();
    let id = Uuid::now_v7();
    let waiter = waiters.register(id);
    let task = tokio::spawn(waiter.wait(budget(10_000, 2_000, Duration::from_secs(2))));
    // Let the task start (and arm its timer) before moving the clock.
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_millis(9_999)).await;
    assert!(!task.is_finished());
    tokio::time::advance(Duration::from_millis(1)).await;
    assert!(task.await.unwrap().is_none());
    assert!(
        waiters.is_empty(),
        "the waiter was dropped with the finished wait"
    );
}
