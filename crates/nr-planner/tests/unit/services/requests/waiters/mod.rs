use std::time::Duration;

use uuid::Uuid;

use super::*;

fn result(id: TaskId) -> TaskResult {
    TaskResult::Success {
        task_id: id,
        artifacts: vec![],
        scraper: None,
        total_ms: 7,
        pages: Vec::new(),
        not_made: Vec::new(),
    }
}

#[tokio::test(start_paused = true)]
async fn delivers_to_registered_waiter() {
    let waiters = Waiters::new();
    let id = Uuid::now_v7();
    let waiter = waiters.register(id);
    assert_eq!(waiters.len(), 1);
    assert!(waiters.complete(result(id)));
    let got = waiter.wait(Duration::from_secs(1)).await.unwrap();
    assert_eq!(got.task_id(), id);
    assert_eq!(waiters.len(), 0);
}

#[tokio::test]
async fn result_before_await_is_kept() {
    let waiters = Waiters::new();
    let id = Uuid::now_v7();
    let mut waiter = waiters.register(id);
    assert!(waiters.complete(result(id)));
    assert_eq!(waiter.recv().await.unwrap().total_ms(), 7);
}

#[tokio::test]
async fn unknown_task_is_ignored() {
    let waiters = Waiters::new();
    let _w = waiters.register(Uuid::now_v7());
    assert!(!waiters.complete(result(Uuid::now_v7())));
    assert_eq!(waiters.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn timeout_unregisters() {
    let waiters = Waiters::new();
    let id = Uuid::now_v7();
    let waiter = waiters.register(id);
    assert!(waiter.wait(Duration::from_millis(50)).await.is_none());
    assert_eq!(waiters.len(), 0);
    // A late result finds nobody and is dropped.
    assert!(!waiters.complete(result(id)));
}

#[tokio::test]
async fn drop_unregisters() {
    let waiters = Waiters::new();
    let id = Uuid::now_v7();
    drop(waiters.register(id));
    assert_eq!(waiters.len(), 0);
}

#[tokio::test(start_paused = true)]
async fn abandoned_request_unregisters() {
    // What happens when a client disconnects: axum drops the future.
    let waiters = Waiters::new();
    let id = Uuid::now_v7();
    let waiter = waiters.register(id);
    let handle = tokio::spawn(waiter.wait(Duration::from_secs(3600)));
    tokio::task::yield_now().await;
    handle.abort();
    let _ = handle.await;
    assert_eq!(waiters.len(), 0);
}

#[tokio::test(start_paused = true)]
async fn recv_is_cancel_safe() {
    let waiters = Waiters::new();
    let id = Uuid::now_v7();
    let mut waiter = waiters.register(id);
    tokio::select! {
        _ = waiter.recv() => panic!("nothing sent yet"),
        () = tokio::time::sleep(Duration::from_millis(5)) => {}
    }
    assert!(waiters.complete(result(id)));
    assert!(waiter.recv().await.is_some());
}
