//! A parent's turns, from what its task holds to what it writes.

use std::sync::Arc;

use nr_shared::model::{
    CrawlPage, CrawlSpec, Ended, FailureReason, LiveState, SitemapUse, TaskId, TaskResult,
    TaskSpec, TaskTypeSpec,
};
use nr_shared::tasks::{TRAFFIC_LIMIT_BYTES, TaskSnapshot};
use nr_shared::time::Clock;
use nr_testing::site::Refuses;
use uuid::Uuid;

/// A finished crawl's pages.
fn pages(result: &TaskResult) -> &[CrawlPage] {
    match result {
        TaskResult::Success { pages, .. } => pages,
        TaskResult::Failed { .. } => &[],
    }
}

use super::*;
use crate::services::parent::files::sample::MemoryFiles;
use crate::services::parent::sample::{SCRAPE_MS, T0, TEXT, collected, key_of, parent, snapshot};
use crate::services::site_walk::sample::{
    LINKS, SITEMAP, crawl_of, file_body, keeping_robots, link, links_body, map_of, robots_body,
    site_walk_service,
};

const PARENT: TaskId = Uuid::from_u128(1);

fn crawl(request: CrawlSpec) -> TaskSpec {
    parent(PARENT, "https://example.com/", TaskTypeSpec::Crawl(request))
}

/// The parent as the pick after `turned` reads it, its plan written once.
fn after(spec: &TaskSpec, turned: Turned) -> (TaskSnapshot, Vec<TaskSpec>) {
    let Turned::Write {
        plan,
        state,
        children,
        ..
    } = turned
    else {
        panic!("not going on");
    };
    let mut read = snapshot(spec.clone());
    read.plan = Some(plan);
    read.parent_state = Some(state);
    read.planned = 1;
    read.status = Some(LiveState::Running);
    (read, children)
}

fn urls(children: &[TaskSpec]) -> Vec<&str> {
    children
        .iter()
        .map(|child| child.url.as_deref().unwrap())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_first_turn_makes_the_start_page_a_child_of_its_own() {
    let service = site_walk_service(Arc::default());
    let spec = crawl(crawl_of(10, 2, SitemapUse::Include));
    let Turned::Write { plan, children, .. } =
        service.turn(&snapshot(spec.clone()), T0 + 5).await.unwrap()
    else {
        panic!("not going on");
    };
    assert_eq!(plan.notes, [spec.country_chosen.note(spec.country)]);
    assert!(plan.steps.is_empty());
    let [child] = children.as_slice() else {
        panic!("one child: {children:?}");
    };
    assert_eq!(child.type_spec, TaskTypeSpec::Scrape);
    assert_eq!(child.parent, Some(PARENT));
    assert_eq!(child.url.as_deref(), Some("https://example.com/"));
    assert_eq!(child.origin.as_deref(), Some("https://example.com"));
    assert_eq!(child.formats, [TEXT, LINKS]);
    assert_eq!(
        (child.country.as_str(), &child.country_chosen),
        ("US", &spec.country_chosen)
    );
    assert_eq!(
        child.deadline_at_ms,
        T0 + 5 + SCRAPE_MS,
        "a scrape's time, from when it is made"
    );
    assert_eq!(child.traffic_limit_bytes, TRAFFIC_LIMIT_BYTES);
    assert_eq!(child.created_at_ms, T0 + 5);
    assert_eq!(child.reply_to, None);
    assert!(child.actions.is_empty() && child.selectors.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_childs_deadline_is_a_scrapes_whatever_its_parents() {
    let service = site_walk_service(Arc::default());
    let spec = crawl(crawl_of(10, 2, SitemapUse::Include));
    // Made a second before its parent's deadline: given a scrape's time all the same, past its
    // parent's.
    let made_at = spec.deadline_at_ms - 1_000;
    let turned = service
        .turn(&snapshot(spec.clone()), made_at)
        .await
        .unwrap();
    let Turned::Write { children, .. } = turned else {
        panic!("not going on");
    };
    let [child] = children.as_slice() else {
        panic!("one child: {children:?}");
    };
    assert_eq!(child.deadline_at_ms, made_at + SCRAPE_MS);
    assert!(child.deadline_at_ms > spec.deadline_at_ms);
}

#[tokio::test(start_paused = true)]
async fn a_childs_end_heard_reads_its_links_and_asks_the_pages_they_lead_to() {
    let files = Arc::new(MemoryFiles::default());
    let service = site_walk_service(files.clone());
    let spec = crawl(crawl_of(10, 2, SitemapUse::Skip));
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let start = &children[0];
    files.put(
        &key_of(start.id, &LINKS),
        links_body(vec![
            link("https://example.com/a", "A", &["content"]),
            link("https://example.com/b#part", "", &[]),
            link("https://example.com/#/route", "", &[]),
        ]),
    );
    read.child_ends = vec![collected(
        start.id,
        start.url.as_deref().unwrap(),
        None,
        &[TEXT, LINKS],
    )];
    read.traffic_bytes = 1_000;
    let (_, children) = after(&spec, service.turn(&read, T0 + 10).await.unwrap());
    // A hash route is a page of its own; any other fragment is dropped.
    assert_eq!(
        urls(&children),
        [
            "https://example.com/a",
            "https://example.com/b",
            "https://example.com/#/route"
        ]
    );
    assert!(children.iter().all(|child| child.formats == [TEXT, LINKS]));
}

#[tokio::test(start_paused = true)]
async fn a_child_is_given_at_most_what_its_parent_has_left_of_its_traffic() {
    let files = Arc::new(MemoryFiles::default());
    let service = site_walk_service(files.clone());
    let spec = crawl(crawl_of(2, 2, SitemapUse::Skip));
    assert_eq!(spec.traffic_limit_bytes, 2 * TRAFFIC_LIMIT_BYTES);
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let start = &children[0];
    files.put(
        &key_of(start.id, &LINKS),
        links_body(vec![link("https://example.com/a", "", &[])]),
    );
    read.child_ends = vec![collected(
        start.id,
        start.url.as_deref().unwrap(),
        None,
        &[TEXT, LINKS],
    )];
    read.traffic_bytes = spec.traffic_limit_bytes - 100;
    let (_, children) = after(&spec, service.turn(&read, T0 + 10).await.unwrap());
    assert_eq!(children[0].traffic_limit_bytes, 100);
}

#[tokio::test(start_paused = true)]
async fn an_end_of_a_child_it_does_not_hold_open_is_ignored() {
    let service = site_walk_service(Arc::default());
    let spec = crawl(crawl_of(10, 2, SitemapUse::Skip));
    let (mut read, _) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    read.child_ends = vec![collected(
        Uuid::from_u128(99),
        "https://example.com/x",
        None,
        &[TEXT],
    )];
    let (_, children) = after(&spec, service.turn(&read, T0 + 10).await.unwrap());
    assert!(children.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_links_artifact_that_cannot_be_read_fails_the_turn() {
    let service = site_walk_service(Arc::default());
    let spec = crawl(crawl_of(10, 2, SitemapUse::Skip));
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let start = &children[0];
    read.child_ends = vec![collected(
        start.id,
        start.url.as_deref().unwrap(),
        None,
        &[TEXT, LINKS],
    )];
    let err = service.turn(&read, T0 + 10).await.unwrap_err();
    assert!(matches!(err, ParentError::Read(_)), "{err:?}");
}

#[tokio::test(start_paused = true)]
async fn a_sitemap_files_names_are_read_by_its_storage_key_and_asked_in_turn() {
    let files = Arc::new(MemoryFiles::default());
    let service = site_walk_service(files.clone());
    let spec = parent(
        PARENT,
        "https://example.com/",
        TaskTypeSpec::Map(map_of(100, SitemapUse::Only)),
    );
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    assert_eq!(
        urls(&children),
        [
            "https://example.com/robots.txt",
            "https://example.com/sitemap.xml"
        ]
    );
    assert!(children.iter().all(|child| child.formats == [SITEMAP]));
    let (robots, root) = (&children[0], &children[1]);
    files.put(
        &key_of(robots.id, &SITEMAP),
        file_body(&["https://example.com/pages.xml"], &[]),
    );
    files.put(
        &key_of(root.id, &SITEMAP),
        file_body(&[], &["https://example.com/a"]),
    );
    read.child_ends = vec![
        collected(robots.id, robots.url.as_deref().unwrap(), None, &[SITEMAP]),
        collected(root.id, root.url.as_deref().unwrap(), None, &[SITEMAP]),
    ];
    let (_, children) = after(&spec, service.turn(&read, T0 + 10).await.unwrap());
    assert_eq!(urls(&children), ["https://example.com/pages.xml"]);
}

#[tokio::test(start_paused = true)]
async fn a_map_closes_with_its_list_stored_and_its_closing_words_last() {
    let files = Arc::new(MemoryFiles::default());
    let service = site_walk_service(files.clone());
    let spec = parent(
        PARENT,
        "https://example.com/",
        TaskTypeSpec::Map(map_of(100, SitemapUse::Skip)),
    );
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let [start] = children.as_slice() else {
        panic!("its start page alone: {children:?}");
    };
    assert_eq!(start.formats, [LINKS]);
    files.put(
        &key_of(start.id, &LINKS),
        links_body(vec![
            link("https://example.com/a", "A", &[]),
            link("https://example.com/b", "", &[]),
        ]),
    );
    read.child_ends = vec![collected(
        start.id,
        start.url.as_deref().unwrap(),
        None,
        &[LINKS],
    )];
    let Turned::Close(Closed { plan, result }) = service.turn(&read, T0 + 10).await.unwrap() else {
        panic!("not closed");
    };
    assert_eq!(
        plan.notes.last().map(String::as_str),
        Some("2 addresses listed")
    );
    assert_eq!(result.status(), Ended::Success);
    assert_eq!(result.total_ms(), 10);
    let [list] = result.artifacts() else {
        panic!("its list alone");
    };
    assert_eq!(list.format, MAP.format);
    // Under the parent's own key, as `storage::key::task_artifact` makes it.
    assert!(list.storage_key.starts_with("a/"));
    assert!(list.storage_key.ends_with(&format!("/{PARENT}/map.json")));
    let (content_type, body) = files.get(&list.storage_key).unwrap();
    assert_eq!(content_type, "application/json");
    let written: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(written["total"], 2);
    assert_eq!(written["url"], "https://example.com/");
}

#[tokio::test(start_paused = true)]
async fn at_its_deadline_a_crawl_with_no_start_page_fails_saying_why_last() {
    let service = site_walk_service(Arc::default());
    let spec = crawl(crawl_of(10, 2, SitemapUse::Include));
    let (mut read, _) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    read.deadline_passed = true;
    let Turned::Close(Closed { plan, result }) = service.turn(&read, T0 + 10).await.unwrap() else {
        panic!("not closed");
    };
    let failure = result.failure().unwrap().0.clone();
    assert_eq!(result.status(), Ended::Failed);
    assert_eq!(
        failure.message,
        "the start page was not collected: its task's time ran out (600000 ms)"
    );
    assert_eq!(failure.reason, FailureReason::Timeout);
    assert_eq!(plan.notes.last(), Some(&failure.message));
}

#[tokio::test(start_paused = true)]
async fn with_its_traffic_spent_a_crawl_delivers_what_it_got() {
    let files = Arc::new(MemoryFiles::default());
    let service = site_walk_service(files.clone());
    let spec = crawl(crawl_of(1, 2, SitemapUse::Skip));
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let start = &children[0];
    files.put(
        &key_of(start.id, &LINKS),
        links_body(vec![link("https://example.com/a", "", &[])]),
    );
    read.child_ends = vec![collected(
        start.id,
        start.url.as_deref().unwrap(),
        None,
        &[TEXT, LINKS],
    )];
    read.traffic_bytes = spec.traffic_limit_bytes;
    let Turned::Close(Closed { plan, result }) = service.turn(&read, T0 + 10).await.unwrap() else {
        panic!("not closed");
    };
    assert_eq!(result.status(), Ended::Success);
    assert_eq!(pages(&result).len(), 1);
    assert_eq!(pages(&result)[0].task_id, start.id);
    let words = plan.notes.last().unwrap();
    assert!(
        words.starts_with(&format!(
            "1 pages collected, 0 failed; stopped: its task reached its limit of traffic: \
             {limit} bytes sent and received through the exits, of {limit}, 0 pages still out",
            limit = spec.traffic_limit_bytes
        )),
        "{words}"
    );
}

/// The site walk, the cleaning rules now refusing every address of `example.com`.
fn refusing() -> SiteWalkService {
    SiteWalkService::new(
        Arc::new(MemoryFiles::default()),
        Making::new(
            Arc::new(Refuses("example.com")),
            false,
            SCRAPE_MS,
            Clock::simulated(T0),
        ),
        LINKS,
        SITEMAP,
    )
}

/// What a first turn that closes the parent at once comes to: its result, and its plan's notes.
async fn closed_at_once(service: &SiteWalkService, spec: &TaskSpec) -> (TaskResult, Vec<String>) {
    let turned = service.turn(&snapshot(spec.clone()), T0 + 5).await.unwrap();
    let Turned::Close(Closed { plan, result }) = turned else {
        panic!("not closed: {turned:?}");
    };
    (result, plan.notes)
}

#[tokio::test(start_paused = true)]
async fn a_map_whose_first_turn_asks_nothing_fails_at_once_having_found_nothing() {
    let spec = parent(
        PARENT,
        "https://example.com/",
        TaskTypeSpec::Map(map_of(100, SitemapUse::Only)),
    );
    let (result, notes) = closed_at_once(&refusing(), &spec).await;
    assert_eq!(result.status(), Ended::Failed);
    let failure = result.failure().unwrap().0.clone();
    assert_eq!(
        failure.message,
        "no address was found: no sitemap was found (\
         https://example.com/robots.txt: not asked: no address to ask \
         (no web address, longer than the planner writes, refused by the cleaning rules, or a private host); \
         https://example.com/sitemap.xml: not asked: no address to ask \
         (no web address, longer than the planner writes, refused by the cleaning rules, or a private host))"
    );
    assert_eq!(failure.reason, FailureReason::Internal);
    assert_eq!(notes.last(), Some(&failure.message), "its closing words");
}

#[tokio::test(start_paused = true)]
async fn a_crawl_whose_start_page_cannot_be_asked_fails_at_once() {
    let spec = crawl(crawl_of(10, 2, SitemapUse::Include));
    let (result, notes) = closed_at_once(&refusing(), &spec).await;
    assert_eq!(result.status(), Ended::Failed);
    assert!(pages(&result).is_empty());
    let failure = result.failure().unwrap().0.clone();
    assert_eq!(
        failure.message,
        "the start page was not collected: https://example.com/: not asked: no address to ask \
         (no web address, longer than the planner writes, refused by the cleaning rules, or a private host)"
    );
    assert_eq!(failure.reason, FailureReason::Internal);
    assert_eq!(notes.last(), Some(&failure.message), "its closing words");
}

#[tokio::test(start_paused = true)]
async fn a_crawl_whose_turn_cannot_go_on_closes_with_what_it_got() {
    let files = Arc::new(MemoryFiles::default());
    let service = site_walk_service(files.clone());
    let spec = crawl(crawl_of(10, 2, SitemapUse::Skip));
    let (read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let start = &children[0];
    files.put(
        &key_of(start.id, &LINKS),
        links_body(vec![link("https://example.com/a", "", &[])]),
    );
    let mut read = read;
    read.child_ends = vec![collected(
        start.id,
        start.url.as_deref().unwrap(),
        None,
        &[TEXT, LINKS],
    )];
    let (mut read, more) = after(&spec, service.turn(&read, T0 + 10).await.unwrap());
    assert_eq!(more.len(), 1);
    // The page /a ended, but its links cannot be read.
    read.child_ends = vec![collected(
        more[0].id,
        more[0].url.as_deref().unwrap(),
        None,
        &[TEXT, LINKS],
    )];
    assert!(service.turn(&read, T0 + 20).await.is_err());
    let Closed { plan, result } = service
        .cut(&read, &Cut::could_not_go_on("the worker is down"), T0 + 30)
        .await
        .unwrap();
    assert_eq!(result.status(), Ended::Success);
    assert_eq!(pages(&result).len(), 1);
    assert_eq!(pages(&result)[0].task_id, start.id);
    assert!(
        plan.notes.last().unwrap().starts_with(
            "1 pages collected, 0 failed; stopped: the planner could not go on: the worker is down, \
             1 pages still out or not begun"
        ),
        "{:?}",
        plan.notes.last()
    );
}

#[tokio::test(start_paused = true)]
async fn a_crawl_whose_first_turn_cannot_go_on_fails_with_its_start_page() {
    let service = site_walk_service(Arc::default());
    let spec = crawl(crawl_of(10, 2, SitemapUse::Skip));
    let Closed { result, .. } = service
        .cut(
            &snapshot(spec),
            &Cut::could_not_go_on("the worker is down"),
            T0,
        )
        .await
        .unwrap();
    let failure = result.failure().unwrap().0.clone();
    assert_eq!(result.status(), Ended::Failed);
    assert_eq!(
        failure.message,
        "the start page was not collected: the planner could not go on: the worker is down"
    );
    assert_eq!(failure.reason, FailureReason::Unavailable);
}

/// A crawl that keeps to its site's robots.txt, `text`, after its turn that heard the file.
async fn robots_heard(
    service: &SiteWalkService,
    files: &MemoryFiles,
    spec: &TaskSpec,
    text: &str,
) -> Turned {
    let (mut read, children) = after(
        spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let [robots] = children.as_slice() else {
        panic!("its robots.txt alone: {children:?}");
    };
    assert_eq!(
        robots.url.as_deref(),
        Some("https://example.com/robots.txt")
    );
    assert_eq!(robots.formats, [SITEMAP]);
    files.put(&key_of(robots.id, &SITEMAP), robots_body(text, &[]));
    read.child_ends = vec![collected(
        robots.id,
        robots.url.as_deref().unwrap(),
        None,
        &[SITEMAP],
    )];
    service.turn(&read, T0 + 10).await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_crawl_that_keeps_to_robots_txt_asks_it_first_and_its_start_page_once_allowed() {
    let files = Arc::new(MemoryFiles::default());
    let service = site_walk_service(files.clone());
    let spec = crawl(keeping_robots(crawl_of(10, 2, SitemapUse::Include)));
    let turned = robots_heard(
        &service,
        &files,
        &spec,
        "User-agent: *\nDisallow: /private\n",
    )
    .await;
    let (_, children) = after(&spec, turned);
    assert_eq!(urls(&children), ["https://example.com/"]);
    assert_eq!(children[0].formats, [TEXT, LINKS]);
}

#[tokio::test(start_paused = true)]
async fn a_crawl_whose_start_robots_txt_disallows_fails_with_nothing_collected() {
    let files = Arc::new(MemoryFiles::default());
    let service = site_walk_service(files.clone());
    let spec = crawl(keeping_robots(crawl_of(10, 2, SitemapUse::Include)));
    let turned = robots_heard(&service, &files, &spec, "User-agent: *\nDisallow: /\n").await;
    let Turned::Close(Closed { plan, result }) = turned else {
        panic!("not closed: {turned:?}");
    };
    assert_eq!(result.status(), Ended::Failed);
    assert!(pages(&result).is_empty());
    let failure = result.failure().unwrap().0.clone();
    assert_eq!(
        failure.message,
        "the start page was not collected: robots.txt disallows it"
    );
    assert_eq!(failure.reason, FailureReason::Disallowed);
    assert_eq!(
        plan.notes.last(),
        Some(&failure.message),
        "its closing words"
    );
}

/// What a turn that goes on comes to: its children and when a child its pace held back is due.
fn made(turned: &Turned) -> (Vec<&str>, Option<u64>) {
    let Turned::Write {
        children,
        pace_due_at_ms,
        ..
    } = turned
    else {
        panic!("not going on: {turned:?}");
    };
    (urls(children), *pace_due_at_ms)
}

#[tokio::test(start_paused = true)]
async fn a_crawl_its_robots_txt_paces_makes_one_child_a_turn_and_says_when_the_next_is_due() {
    let files = Arc::new(MemoryFiles::default());
    let service = site_walk_service(files.clone());
    let spec = crawl(keeping_robots(crawl_of(10, 2, SitemapUse::Skip)));
    let turned = service.turn(&snapshot(spec.clone()), T0).await.unwrap();
    assert_eq!(
        made(&turned),
        (vec!["https://example.com/robots.txt"], None)
    );
    let (mut read, children) = after(&spec, turned);
    let robots = &children[0];
    files.put(
        &key_of(robots.id, &SITEMAP),
        robots_body("User-agent: *\nCrawl-delay: 2\n", &[]),
    );
    read.child_ends = vec![collected(
        robots.id,
        robots.url.as_deref().unwrap(),
        None,
        &[SITEMAP],
    )];

    // Its robots.txt heard: the start page is due the delay after the robots.txt was made.
    let turned = service.turn(&read, T0 + 10).await.unwrap();
    assert_eq!(made(&turned), (Vec::new(), Some(T0 + 2_000)));
    let (read, _) = after(&spec, turned);

    // Its pace falls due: the turn it wakes makes the start page.
    let turned = service.turn(&read, T0 + 2_000).await.unwrap();
    assert_eq!(made(&turned), (vec!["https://example.com/"], None));
    let (mut read, children) = after(&spec, turned);
    let start = &children[0];
    files.put(
        &key_of(start.id, &LINKS),
        links_body(vec![
            link("https://example.com/a", "A", &["content"]),
            link("https://example.com/b", "B", &["content"]),
        ]),
    );
    read.child_ends = vec![collected(
        start.id,
        start.url.as_deref().unwrap(),
        None,
        &[TEXT, LINKS],
    )];
    let turned = service.turn(&read, T0 + 2_500).await.unwrap();
    assert_eq!(made(&turned), (Vec::new(), Some(T0 + 4_000)));
    let (read, _) = after(&spec, turned);
    let turned = service.turn(&read, T0 + 4_000).await.unwrap();
    assert_eq!(
        made(&turned),
        (vec!["https://example.com/a"], Some(T0 + 6_000))
    );
    let (mut read, children) = after(&spec, turned);

    // Woken before its pace by a child's end: no child, the same due.
    let a = &children[0];
    files.put(&key_of(a.id, &LINKS), links_body(Vec::new()));
    read.child_ends = vec![collected(
        a.id,
        a.url.as_deref().unwrap(),
        None,
        &[TEXT, LINKS],
    )];
    let turned = service.turn(&read, T0 + 5_000).await.unwrap();
    assert_eq!(made(&turned), (Vec::new(), Some(T0 + 6_000)));
    let (read, _) = after(&spec, turned);
    let turned = service.turn(&read, T0 + 6_000).await.unwrap();
    assert_eq!(made(&turned), (vec!["https://example.com/b"], None));
}

#[tokio::test(start_paused = true)]
async fn a_map_is_never_paced() {
    let files = Arc::new(MemoryFiles::default());
    let service = site_walk_service(files.clone());
    let spec = parent(
        PARENT,
        "https://example.com/",
        TaskTypeSpec::Map(map_of(100, SitemapUse::Only)),
    );
    let (mut read, children) = after(
        &spec,
        service.turn(&snapshot(spec.clone()), T0).await.unwrap(),
    );
    let (robots, root) = (&children[0], &children[1]);
    files.put(
        &key_of(robots.id, &SITEMAP),
        robots_body(
            "User-agent: *\nCrawl-delay: 30\n",
            &[
                "https://example.com/pages.xml",
                "https://example.com/more.xml",
            ],
        ),
    );
    files.put(
        &key_of(root.id, &SITEMAP),
        file_body(&[], &["https://example.com/a"]),
    );
    read.child_ends = vec![
        collected(robots.id, robots.url.as_deref().unwrap(), None, &[SITEMAP]),
        collected(root.id, root.url.as_deref().unwrap(), None, &[SITEMAP]),
    ];
    let turned = service.turn(&read, T0 + 10).await.unwrap();
    assert_eq!(
        made(&turned),
        (
            vec![
                "https://example.com/pages.xml",
                "https://example.com/more.xml"
            ],
            None
        )
    );
}
