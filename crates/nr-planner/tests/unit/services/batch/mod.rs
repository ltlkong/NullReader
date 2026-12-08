//! A batch's turns, from what its task holds to what it writes.

use nr_shared::model::Country;
use nr_shared::model::{
    Action, CountryChoice, FailureReason, LiveState, ScraperKind, Selectors, TaskEnd, TaskId,
    TaskResult, TaskSpec, TaskTypeSpec, UrlPlace,
};
use nr_shared::tasks::TaskSnapshot;
use uuid::Uuid;

use super::*;
use crate::services::batch::sample::{batch_service, batch_task, batch_url};
use crate::services::parent::sample::{
    BUDGET, SCRAPE_MS, T0, TEXT, collected, failed, parent, snapshot,
};

const PARENT: TaskId = Uuid::from_u128(1);

const GERMAN: &str = "https://shop.example.de/a";
const FRENCH: &str = "https://shop.example.fr/b";
const PLAIN: &str = "https://example.com/c";

/// The batch as the pick after `turned` reads it, its plan written once.
fn after(spec: &TaskSpec, turned: Turned) -> (TaskSnapshot, Vec<TaskSpec>) {
    let Turned::Write {
        plan,
        state,
        children,
        pace_due_at_ms,
    } = turned
    else {
        panic!("not going on");
    };
    assert_eq!(pace_due_at_ms, None);
    let mut read = snapshot(spec.clone());
    read.plan = Some(plan);
    read.parent_state = Some(state);
    read.planned = 1;
    read.status = Some(LiveState::Running);
    (read, children)
}

/// The batch's result, and its closing words.
fn closed(turned: Turned) -> (TaskResult, String) {
    let Turned::Close(Closed { plan, result }) = turned else {
        panic!("not closed");
    };
    (result, plan.notes.last().unwrap().clone())
}

/// The ids and results of a closed batch's pages, in its request's order.
fn results_of(result: &TaskResult) -> Vec<(TaskId, Option<TaskResult>)> {
    let pages = match result {
        TaskResult::Success { results, .. } | TaskResult::Failed { results, .. } => results,
    };
    pages
        .iter()
        .map(|page| (page.task_id, page.result.clone()))
        .collect()
}

fn selectors() -> Selectors {
    serde_json::from_value(serde_json::json!({ "title": { "css": "h1" } })).unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_first_turn_makes_a_child_of_each_address_with_the_batchs_asks_and_its_own_country() {
    let service = batch_service();
    let mut spec = batch_task(PARENT, &[GERMAN, FRENCH, PLAIN]);
    spec.actions = vec![Action::Wait { ms: 10 }];
    spec.selectors = selectors();
    let (read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0 + 5).await.unwrap(),
    );
    let urls: Vec<&str> = children.iter().map(|c| c.url.as_deref().unwrap()).collect();
    assert_eq!(urls, [GERMAN, FRENCH, PLAIN], "in the request's order");
    for child in &children {
        assert_eq!(child.type_spec, TaskTypeSpec::Scrape);
        assert_eq!(child.parent, Some(PARENT));
        assert_eq!(child.original_url, child.url);
        assert_eq!(child.formats, [TEXT]);
        assert_eq!(child.actions, [Action::Wait { ms: 10 }]);
        assert_eq!(child.selectors, selectors());
        assert_eq!(child.deadline_at_ms, T0 + 5 + SCRAPE_MS);
        assert_eq!(
            child.traffic_limit_bytes,
            nr_shared::tasks::TRAFFIC_LIMIT_BYTES
        );
    }
    // Each its own country, as a scrape's is chosen: Germany is served, France is not.
    assert_eq!(children[0].country, "DE");
    assert_eq!(
        children[0].country_chosen,
        CountryChoice::Url {
            place: UrlPlace::TopLevelDomain,
            written: "de".into()
        }
    );
    assert_eq!(
        (children[1].country.as_str(), &children[1].country_chosen),
        ("US", &CountryChoice::Default)
    );
    assert_eq!(
        (children[2].country.as_str(), &children[2].country_chosen),
        ("US", &CountryChoice::Default)
    );
    // A later turn that heard nothing makes none and goes on.
    let (_, more) = after(&spec, service.turn(&read, T0 + 10).await.unwrap());
    assert!(more.is_empty());
}

/// An address is cleaned once, when the request is taken: a turn asks it as cleaned, whatever the
/// cleaning rules say now, its address as sent its child's original.
#[tokio::test(start_paused = true)]
async fn a_child_is_asked_at_its_address_as_cleaned_when_the_request_was_taken() {
    let service = batch_service();
    let sent = "HTTPS://Example.com/c?utm_source=x";
    let kind = TaskTypeSpec::Batch(BatchSpec {
        urls: vec![batch_url(sent, PLAIN)],
    });
    let spec = parent(PARENT, PLAIN, kind);
    let (_, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let [child] = children.as_slice() else {
        panic!("one child: {children:?}");
    };
    assert_eq!(child.url.as_deref(), Some(PLAIN));
    assert_eq!(child.original_url.as_deref(), Some(sent));
    assert_eq!(child.origin.as_deref(), Some("https://example.com"));
}

#[tokio::test(start_paused = true)]
async fn a_country_the_request_named_is_every_childs() {
    let service = batch_service();
    let mut spec = batch_task(PARENT, &[GERMAN, FRENCH]);
    spec.country = Country::from_static("JP");
    spec.country_chosen = CountryChoice::Named;
    let (_, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    for child in &children {
        assert_eq!(
            (child.country.as_str(), &child.country_chosen),
            ("JP", &CountryChoice::Named)
        );
    }
}

#[tokio::test(start_paused = true)]
async fn an_address_given_twice_is_a_child_and_a_result_each_time() {
    let service = batch_service();
    let spec = batch_task(PARENT, &[PLAIN, PLAIN]);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let [one, two] = children.as_slice() else {
        panic!("two children: {children:?}");
    };
    assert_ne!(one.id, two.id);
    assert_eq!(one.url, two.url);
    read.child_ends = vec![
        collected(two.id, PLAIN, None, &[TEXT]),
        collected(one.id, PLAIN, None, &[TEXT]),
    ];
    let (result, words) = closed(service.turn(&read, T0 + 100).await.unwrap());
    let ids: Vec<TaskId> = results_of(&result).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, [one.id, two.id]);
    assert_eq!(words, "2 pages collected, 0 failed");
}

#[tokio::test(start_paused = true)]
async fn once_every_child_ended_it_succeeds_with_each_result_in_the_requests_order() {
    let service = batch_service();
    let spec = batch_task(PARENT, &[GERMAN, FRENCH, PLAIN]);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    // The last address's child ends first; the first's fails.
    read.child_ends = vec![collected(children[2].id, PLAIN, None, &[TEXT])];
    let (mut read, more) = after(&spec, service.turn(&read, T0 + 50).await.unwrap());
    assert!(more.is_empty(), "nothing more to make");
    read.child_ends = vec![
        failed(children[0].id, GERMAN, "404 at the site"),
        collected(children[1].id, FRENCH, None, &[TEXT]),
    ];
    let (result, words) = closed(service.turn(&read, T0 + 100).await.unwrap());
    let TaskResult::Success {
        task_id,
        artifacts,
        scraper,
        ..
    } = &result
    else {
        panic!("a success: {result:?}");
    };
    assert_eq!(*task_id, PARENT);
    assert!(artifacts.is_empty() && scraper.is_none());
    let results = results_of(&result);
    let ids: Vec<TaskId> = results.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, children.iter().map(|c| c.id).collect::<Vec<_>>());
    let first = results[0].1.clone().unwrap();
    let (cause, ended) = first.failure().unwrap();
    assert_eq!(cause.message, "404 at the site");
    assert_eq!(*ended, TaskEnd::NoRoute);
    assert_eq!(first.total_ms(), 700);
    let third = results[2].1.clone().unwrap();
    assert_eq!(third.artifacts().len(), 1);
    assert_eq!(third.scraper().map(ScraperKind::as_str), Some("light-a"));
    assert_eq!(words, "2 pages collected, 1 failed");
}

#[tokio::test(start_paused = true)]
async fn with_no_page_collected_it_fails_with_its_first_addresss_failure_and_every_result() {
    let service = batch_service();
    let spec = batch_task(PARENT, &[GERMAN, FRENCH]);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    read.child_ends = vec![
        failed(children[1].id, FRENCH, "second refused"),
        failed(children[0].id, GERMAN, "first refused"),
    ];
    let (result, words) = closed(service.turn(&read, T0 + 100).await.unwrap());
    let (cause, ended) = result.failure().expect("failed");
    assert_eq!(cause.message, "no page was collected: first refused");
    assert_eq!(
        cause.reason,
        FailureReason::HttpStatus,
        "the first's reason"
    );
    assert_eq!(*ended, TaskEnd::Closed);
    let results = results_of(&result);
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|(_, r)| r.as_ref().is_some_and(|r| r.failure().is_some()))
    );
    assert_eq!(words, "0 pages collected, 2 failed");
}

#[tokio::test(start_paused = true)]
async fn at_its_deadline_it_delivers_what_it_got_its_open_children_listed_as_open() {
    let service = batch_service();
    let spec = batch_task(PARENT, &[GERMAN, FRENCH, PLAIN]);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    read.child_ends = vec![collected(children[1].id, FRENCH, None, &[TEXT])];
    read.deadline_passed = true;
    let (result, words) = closed(service.turn(&read, T0 + BUDGET).await.unwrap());
    assert!(matches!(result, TaskResult::Success { .. }), "{result:?}");
    let results = results_of(&result);
    assert_eq!(results[0], (children[0].id, None));
    assert!(results[1].1.is_some());
    assert_eq!(results[2], (children[2].id, None));
    assert_eq!(
        words,
        format!(
            "1 pages collected, 0 failed; stopped: its task's time ran out ({BUDGET} ms), 2 pages \
             still out"
        )
    );

    // With nothing collected and its first page still open, the deadline is its failure.
    let mut read = read.clone();
    read.child_ends.clear();
    let (result, _) = closed(service.turn(&read, T0 + BUDGET).await.unwrap());
    let (cause, ended) = result.failure().expect("failed");
    assert_eq!(cause.reason, FailureReason::Timeout);
    assert_eq!(
        cause.message,
        format!("no page was collected: its task's time ran out ({BUDGET} ms)")
    );
    assert_eq!(*ended, TaskEnd::Closed);
    assert_eq!(results_of(&result).len(), 3, "every address listed");
}

#[tokio::test(start_paused = true)]
async fn a_batch_its_turns_could_not_go_on_is_closed_with_what_it_got() {
    let service = batch_service();
    let spec = batch_task(PARENT, &[GERMAN, FRENCH]);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    // The ends that turn could not take count as still out.
    read.child_ends = vec![collected(children[0].id, GERMAN, None, &[TEXT])];
    let cut = Cut::could_not_go_on("a read failed");
    let Closed { plan, result } = service.cut(&read, &cut, T0 + 10).await.unwrap();
    let (cause, _) = result.failure().expect("nothing was taken");
    assert_eq!(cause.reason, FailureReason::Unavailable);
    assert_eq!(
        cause.message,
        "no page was collected: the planner could not go on: a read failed"
    );
    assert_eq!(
        plan.notes.last().unwrap(),
        "0 pages collected, 0 failed; stopped: the planner could not go on: a read failed, 2 \
         pages still out"
    );
    assert_eq!(
        results_of(&result),
        [(children[0].id, None), (children[1].id, None)]
    );
}
