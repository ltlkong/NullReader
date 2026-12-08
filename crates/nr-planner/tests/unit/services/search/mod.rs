//! A search's turns, from what its task holds to what it writes.

use std::sync::Arc;

use nr_shared::model::{FailureReason, LiveState, TaskId, TaskResult, TaskSpec, TaskTypeSpec};
use nr_shared::tasks::TaskSnapshot;
use uuid::Uuid;

use super::*;
use crate::services::parent::files::sample::MemoryFiles;
use crate::services::parent::sample::{SCRAPE_MS, T0, collected, failed, key_of, snapshot};
use crate::services::search::sample::{
    StubApi, VALUES, hit, search_of, search_service, search_task, values_body, with_apis,
};

const PARENT: TaskId = Uuid::from_u128(1);

/// The first result page of a search of `rust` on Bing.
const BING_FIRST: &str = "https://www.bing.com/search?first=1&q=rust";

fn on_bing(limit: u32) -> TaskSpec {
    search_task(PARENT, BING_FIRST, search_of("rust", "bing", limit))
}

/// The search as the pick after `turned` reads it, its plan written once.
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

/// The list a closed search stored, read back, and its closing words.
fn listed(files: &MemoryFiles, turned: Turned) -> (serde_json::Value, String) {
    let Turned::Close(Closed { plan, result }) = turned else {
        panic!("not closed");
    };
    let TaskResult::Success { artifacts, .. } = result else {
        panic!("not a success: {result:?}");
    };
    let [list] = artifacts.as_slice() else {
        panic!("one artifact: {artifacts:?}");
    };
    assert_eq!(list.format, SEARCH.format);
    let (content_type, body) = files.get(&list.storage_key).unwrap();
    assert_eq!(content_type, "application/json");
    (
        serde_json::from_slice(&body).unwrap(),
        plan.notes.last().unwrap().clone(),
    )
}

/// Ten results of a page, `first` the first's number, each its link as Bing writes it to its target
/// itself.
fn page_of(first: u32) -> Vec<(String, String, String)> {
    (first..first + 10)
        .map(|n| {
            (
                format!("https://r{n}.example/"),
                format!("R{n}"),
                format!("S{n}"),
            )
        })
        .collect()
}

fn body(results: &[(String, String, String)]) -> Vec<u8> {
    let borrowed: Vec<(&str, &str, &str)> = results
        .iter()
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
        .collect();
    values_body(&borrowed, 10)
}

#[tokio::test(start_paused = true)]
async fn a_first_turn_asks_the_first_result_page_with_its_engines_selectors() {
    let service = search_service(Arc::default());
    let spec = on_bing(10);
    let turned = service.turn(&snapshot(spec.clone()), T0 + 5).await.unwrap();
    let (_, children) = after(&spec, turned);
    let [child] = children.as_slice() else {
        panic!("one child: {children:?}");
    };
    assert_eq!(child.type_spec, TaskTypeSpec::Scrape);
    assert_eq!(child.parent, Some(PARENT));
    assert_eq!(child.url.as_deref(), Some(BING_FIRST));
    assert_eq!(child.formats, [VALUES]);
    assert_eq!(child.selectors, engines::named("bing").unwrap().selectors());
    assert_eq!(child.deadline_at_ms, T0 + 5 + SCRAPE_MS);
    assert_eq!(child.country, "US");
}

/// A `DuckDuckGo` page's values file: its results as `body` writes them, and its Next form's
/// fields.
fn duckduckgo_body(results: &[(String, String, String)], form: &[(&str, &str)]) -> Vec<u8> {
    let mut read: serde_json::Value = serde_json::from_slice(&body(results)).unwrap();
    for (name, value) in form {
        read["values"][*name] = serde_json::json!(value);
    }
    serde_json::to_vec(&read).unwrap()
}

#[tokio::test(start_paused = true)]
async fn duckduckgos_next_page_is_asked_with_the_fields_its_page_read_and_one_without_is_the_last()
{
    let files = Arc::new(MemoryFiles::default());
    let service = search_service(files.clone());
    let first_url = "https://html.duckduckgo.com/html/?q=rust";
    let spec = search_task(PARENT, first_url, search_of("rust", "duckduckgo", 30));
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let first = &children[0];
    assert_eq!(first.url.as_deref(), Some(first_url));
    files.put(
        &key_of(first.id, &VALUES),
        duckduckgo_body(
            &page_of(0),
            &[("next_s", "10"), ("next_dc", "11"), ("next_vqd", "4-225")],
        ),
    );
    read.child_ends = vec![collected(
        first.id,
        first.url.as_deref().unwrap(),
        None,
        &[VALUES],
    )];
    let (mut read, children) = after(&spec, service.turn(&read, T0 + 10).await.unwrap());
    let [second] = children.as_slice() else {
        panic!("one child: {children:?}");
    };
    assert_eq!(
        second.url.as_deref(),
        Some(
            "https://html.duckduckgo.com/html/?api=d.js&dc=11&kl=wt-wt&nextParams=&o=json&q=rust&s=10&v=l&vqd=4-225"
        )
    );
    // The second page has no Next form: it is the last.
    files.put(
        &key_of(second.id, &VALUES),
        duckduckgo_body(&page_of(10), &[]),
    );
    read.child_ends = vec![collected(
        second.id,
        second.url.as_deref().unwrap(),
        None,
        &[VALUES],
    )];
    let (list, words) = listed(&files, service.turn(&read, T0 + 20).await.unwrap());
    let results = list["results"].as_array().unwrap();
    assert_eq!(results.len(), 20);
    assert_eq!(results[10]["url"], "https://r10.example/");
    assert_eq!(
        words,
        "20 results; no page after the last read: the page has no Next form with its vqd: it is the last"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_short_of_the_limit_asks_the_next_and_the_last_stores_the_list() {
    let files = Arc::new(MemoryFiles::default());
    let service = search_service(files.clone());
    let spec = on_bing(15);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let first = &children[0];
    files.put(&key_of(first.id, &VALUES), body(&page_of(0)));
    read.child_ends = vec![collected(
        first.id,
        first.url.as_deref().unwrap(),
        None,
        &[VALUES],
    )];
    let (mut read, children) = after(&spec, service.turn(&read, T0 + 10).await.unwrap());
    let [second] = children.as_slice() else {
        panic!("one child: {children:?}");
    };
    assert_eq!(
        second.url.as_deref(),
        Some("https://www.bing.com/search?first=11&q=rust")
    );
    files.put(&key_of(second.id, &VALUES), body(&page_of(10)));
    read.child_ends = vec![collected(
        second.id,
        second.url.as_deref().unwrap(),
        None,
        &[VALUES],
    )];
    let (list, words) = listed(&files, service.turn(&read, T0 + 20).await.unwrap());
    assert_eq!(list["query"], "rust");
    assert_eq!(list["engine"], "bing");
    let results = list["results"].as_array().unwrap();
    assert_eq!(results.len(), 15);
    assert_eq!(
        results[0],
        serde_json::json!({"url": "https://r0.example/", "title": "R0", "snippet": "S0"})
    );
    assert_eq!(results[14]["url"], "https://r14.example/");
    assert_eq!(words, "15 results");
}

#[tokio::test(start_paused = true)]
async fn an_end_of_another_child_is_not_heard_and_the_search_waits() {
    let service = search_service(Arc::default());
    let spec = on_bing(10);
    let (mut read, _) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    read.child_ends = vec![collected(
        Uuid::from_u128(99),
        "https://x.example/",
        None,
        &[VALUES],
    )];
    let (_, children) = after(&spec, service.turn(&read, T0 + 10).await.unwrap());
    assert!(children.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_page_whose_values_were_not_made_lists_nothing_and_ends_it() {
    let files = Arc::new(MemoryFiles::default());
    let service = search_service(files.clone());
    let spec = on_bing(10);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let first = &children[0];
    read.child_ends = vec![collected(
        first.id,
        first.url.as_deref().unwrap(),
        None,
        &[],
    )];
    let (list, words) = listed(&files, service.turn(&read, T0 + 10).await.unwrap());
    assert_eq!(list["results"], serde_json::json!([]));
    assert_eq!(words, "0 results");
}

#[tokio::test(start_paused = true)]
async fn its_first_page_not_collected_fails_it() {
    let service = search_service(Arc::default());
    let spec = on_bing(10);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let first = &children[0];
    read.child_ends = vec![failed(
        first.id,
        first.url.as_deref().unwrap(),
        "the site answered 503",
    )];
    let Turned::Close(Closed { plan, result }) = service.turn(&read, T0 + 10).await.unwrap() else {
        panic!("not closed");
    };
    let TaskResult::Failed { cause: error, .. } = result else {
        panic!("not failed");
    };
    assert_eq!(
        error.message,
        "the result page was not collected: the site answered 503"
    );
    assert_eq!(plan.notes.last(), Some(&error.message));
}

#[tokio::test(start_paused = true)]
async fn a_values_file_that_cannot_be_read_fails_the_turn_which_the_planner_then_cuts() {
    let files = Arc::new(MemoryFiles::default());
    let service = search_service(files.clone());
    let spec = on_bing(10);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let first = &children[0];
    read.child_ends = vec![collected(
        first.id,
        first.url.as_deref().unwrap(),
        None,
        &[VALUES],
    )];
    let err = service.turn(&read, T0 + 10).await.unwrap_err();
    assert!(matches!(err, ParentError::Read(_)), "{err:?}");
    let cut = Cut::could_not_go_on(&err.to_string());
    let closed = service.cut(&read, &cut, T0 + 20).await.unwrap();
    let TaskResult::Failed { cause: error, .. } = closed.result else {
        panic!("not failed");
    };
    assert_eq!(error.reason, FailureReason::Unavailable);
    assert!(
        error
            .message
            .starts_with("the result page was not collected: the planner could not go on: "),
        "{}",
        error.message
    );
}

#[tokio::test(start_paused = true)]
async fn at_its_deadline_it_closes_with_what_it_got() {
    let files = Arc::new(MemoryFiles::default());
    let service = search_service(files.clone());
    let spec = on_bing(30);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let first = &children[0];
    files.put(&key_of(first.id, &VALUES), body(&page_of(0)));
    read.child_ends = vec![collected(
        first.id,
        first.url.as_deref().unwrap(),
        None,
        &[VALUES],
    )];
    let (mut read, _) = after(&spec, service.turn(&read, T0 + 10).await.unwrap());
    read.deadline_passed = true;
    let (list, words) = listed(&files, service.turn(&read, T0 + 20).await.unwrap());
    assert_eq!(list["results"].as_array().unwrap().len(), 10);
    assert_eq!(
        words,
        "10 results; its task's time ran out (600000 ms), 1 pages still out"
    );
}

#[tokio::test(start_paused = true)]
async fn a_search_api_named_is_asked_and_its_results_listed_with_no_child() {
    let files = Arc::new(MemoryFiles::default());
    let api = StubApi::answering(vec![
        hit("https://a.example/", "A", "a"),
        hit("https://a.example/", "A again", ""),
        hit("https://b.example/", "B", "b"),
        hit("https://c.example/", "C", "c"),
    ]);
    let service = with_apis(
        files.clone(),
        SearchApis::new([api.clone() as Arc<dyn SearchApi>]),
    );
    let spec = search_task(PARENT, "", search_of("rust", "stub", 2));
    let (list, words) = listed(&files, service.turn(&snapshot(spec), T0).await.unwrap());
    assert_eq!(
        api.asked.lock().unwrap().as_slice(),
        [("rust".to_owned(), "US".to_owned(), 2)]
    );
    assert_eq!(list["engine"], "stub");
    assert_eq!(
        list["results"],
        serde_json::json!([
            {"url": "https://a.example/", "title": "A", "snippet": "a"},
            {"url": "https://b.example/", "title": "B", "snippet": "b"},
        ])
    );
    assert_eq!(words, "2 results");
}

#[tokio::test(start_paused = true)]
async fn a_search_api_that_fails_fails_the_search() {
    let api = StubApi::failing("the API refused the key");
    let service = with_apis(Arc::default(), SearchApis::new([api as Arc<dyn SearchApi>]));
    let spec = search_task(PARENT, "", search_of("rust", "stub", 10));
    let Turned::Close(Closed { result, .. }) = service.turn(&snapshot(spec), T0).await.unwrap()
    else {
        panic!("not closed");
    };
    let TaskResult::Failed { cause: error, .. } = result else {
        panic!("not failed");
    };
    assert_eq!(
        (error.reason, error.message.as_str()),
        (
            FailureReason::Unavailable,
            "the search API stub failed: the API refused the key"
        )
    );
}

/// A search on an API picked after its deadline does not ask the API: it fails as one whose API did
/// not answer within its task's time.
#[tokio::test(start_paused = true)]
async fn a_search_api_is_not_asked_once_its_time_ran_out() {
    let api = StubApi::answering(vec![hit("https://a.example/", "A", "a")]);
    let service = with_apis(
        Arc::default(),
        SearchApis::new([api.clone() as Arc<dyn SearchApi>]),
    );
    let mut read = snapshot(search_task(PARENT, "", search_of("rust", "stub", 10)));
    read.deadline_passed = true;
    let Turned::Close(Closed { result, .. }) = service.turn(&read, T0).await.unwrap() else {
        panic!("not closed");
    };
    assert!(api.asked.lock().unwrap().is_empty());
    let TaskResult::Failed { cause: error, .. } = result else {
        panic!("not failed");
    };
    assert_eq!(
        (error.reason, error.message.as_str()),
        (
            FailureReason::Timeout,
            "the search API stub did not answer within its task's time"
        )
    );
}
