use std::time::Duration;

use nr_shared::model::{TaskId, TaskResult};
use nr_shared::time::Clock;
use tokio::time::Instant;
use uuid::Uuid;

use crate::services::requests::waiters::Waiters;

fn result(id: TaskId) -> TaskResult {
    TaskResult::Success {
        task_id: id,
        artifacts: vec![],
        scraper: None,
        total_ms: 1,
        pages: Vec::new(),
        not_made: Vec::new(),
        results: Vec::new(),
        served_from: None,
    }
}

#[tokio::test(start_paused = true)]
async fn completion_message_answers_mid_wait() {
    let clock = Clock::simulated(0);
    let waiters = Waiters::new();
    let id = Uuid::from_u128(1);
    let waiter = waiters.register(id);
    let publisher = {
        let waiters = waiters.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1_500)).await;
            waiters.complete(result(id))
        })
    };
    let start = Instant::now();
    assert!(waiter.wait(&clock, 30_000).await.is_some());
    assert_eq!(start.elapsed(), Duration::from_millis(1_500));
    assert!(publisher.await.unwrap());
}

#[tokio::test(start_paused = true)]
async fn wait_ends_exactly_when_the_clock_reads_its_end() {
    let clock = Clock::simulated(2_000);
    let waiters = Waiters::new();
    let id = Uuid::from_u128(2);
    let waiter = waiters.register(id);
    let task = tokio::spawn(async move { waiter.wait(&clock, 12_000).await });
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

#[tokio::test(start_paused = true)]
async fn an_end_already_passed_does_not_wait() {
    let clock = Clock::simulated(10_000);
    let waiters = Waiters::new();
    let waiter = waiters.register(Uuid::from_u128(3));
    let start = Instant::now();
    assert!(waiter.wait(&clock, 4_000).await.is_none());
    assert_eq!(start.elapsed(), Duration::ZERO);
}
