//! A scrape served from the page an earlier task stored, as the planner looks it up, chooses it and
//! runs it, on a simulated site.

use nr_shared::model::{Ended, FailureReason, RouteState, TaskResult};
use nr_testing::formats::DOC;

use super::route_sim::{Answer, LearnedBefore, Sim, SimLadder};

/// The site the tasks ask for.
const SITE: &str = "https://a.example";
/// The oldest page the second task takes.
const MAX_AGE_MS: u64 = 60_000;

/// A sim whose site gives every kind its page whole, and the task that fetched the page.
async fn fetched() -> (Sim, TaskResult) {
    let mut sim = Sim::new(
        SimLadder::Three,
        LearnedBefore::Nowhere,
        Box::new(|v| Answer::whole(v.scraper)),
    )
    .await;
    let first = sim.task(SITE, &[DOC]).await;
    assert_eq!(first.status, Some(Ended::Success));
    let (_, result) = sim.ended(first.id).expect("ended");
    sim.idle(1_000).await;
    (sim, result)
}

#[tokio::test(start_paused = true)]
async fn a_scrape_takes_the_page_an_earlier_task_stored_while_its_files_are_there() {
    let (mut sim, first) = fetched().await;
    for artifact in first.artifacts() {
        sim.files().put(&artifact.storage_key, "stored");
    }
    let second = sim.task_taking(SITE, &[DOC], MAX_AGE_MS).await;
    assert_eq!(second.status, Some(Ended::Success));
    let (task, result) = sim.ended(second.id).expect("ended");
    let plan = task.plan.expect("planned");
    assert_eq!(plan.steps.len(), 1, "the cached route alone");
    assert_eq!(plan.steps[0].route.state(), RouteState::Cached);
    assert!(
        plan.notes
            .iter()
            .any(|n| n.starts_with("step 0:") && n.contains("served from the page step 0 of task")),
        "{:?}",
        plan.notes
    );
    let o = &task.attempts[0];
    assert_eq!(o.state, RouteState::Cached);
    assert_eq!((o.proxy_id.as_deref(), o.traffic_bytes), (None, 0));
    let from = o.served_from.expect("served");
    assert_eq!((from.task_id, from.step_id), (first.task_id(), 0));
    let TaskResult::Success { served_from, .. } = &result else {
        panic!("a success")
    };
    assert_eq!(*served_from, Some(from), "the answer names it");
    assert_eq!(
        result.artifacts(),
        first.artifacts(),
        "the earlier task's files, referenced"
    );
    // A third task that takes no stored page fetches it.
    let third = sim.task(SITE, &[DOC]).await;
    let (task, _) = sim.ended(third.id).expect("ended");
    assert_eq!(task.attempts[0].served_from, None);
    assert_ne!(task.attempts[0].state, RouteState::Cached);
}

#[tokio::test(start_paused = true)]
async fn a_stored_page_gone_leaves_the_cached_route_out_and_the_page_is_fetched() {
    let (mut sim, _) = fetched().await;
    // Its files are not in the storage: removed since.
    let second = sim.task_taking(SITE, &[DOC], MAX_AGE_MS).await;
    assert_eq!(second.status, Some(Ended::Success));
    let (task, result) = sim.ended(second.id).expect("ended");
    let gone = &task.attempts[0];
    assert_eq!(gone.state, RouteState::Cached);
    assert_eq!(
        gone.failure.as_ref().map(|f| f.reason),
        Some(FailureReason::NoStoredPage)
    );
    let fetched = &task.attempts[1];
    assert!(fetched.ok() && fetched.served_from.is_none());
    assert_ne!(fetched.state, RouteState::Cached);
    let TaskResult::Success { served_from, .. } = &result else {
        panic!("a success")
    };
    assert_eq!(*served_from, None);
}

#[tokio::test(start_paused = true)]
async fn a_page_older_than_the_task_takes_is_not_taken() {
    let (mut sim, first) = fetched().await;
    for artifact in first.artifacts() {
        sim.files().put(&artifact.storage_key, "stored");
    }
    sim.idle(MAX_AGE_MS).await;
    let second = sim.task_taking(SITE, &[DOC], MAX_AGE_MS).await;
    let (task, _) = sim.ended(second.id).expect("ended");
    assert!(
        task.attempts
            .iter()
            .all(|o| o.state != RouteState::Cached && o.served_from.is_none())
    );
}
