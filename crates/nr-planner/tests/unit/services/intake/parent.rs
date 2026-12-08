//! A crawl's or a map's picks (a parent's).

use nr_shared::model::{CrawlPage, Ended, LiveState, SitemapUse};

use super::*;
use crate::services::parent::sample::{BUDGET, TEXT, artifact, key_of, parent};
use crate::services::site_walk::map::MAP;
use crate::services::site_walk::sample::{LINKS, crawl_of, link, links_body, map_of};

/// A finished crawl's pages.
fn pages(result: &TaskResult) -> &[CrawlPage] {
    match result {
        TaskResult::Success { pages, .. } => pages,
        TaskResult::Failed { .. } => &[],
    }
}

const PARENT: TaskId = Uuid::from_u128(500);

/// The parent of `kind` at `https://example.com/`, made now.
fn made(kind: TaskTypeSpec) -> TaskSpec {
    TaskSpec {
        created_at_ms: START_MS,
        deadline_at_ms: START_MS + BUDGET,
        ..parent(PARENT, "https://example.com/", kind)
    }
}

/// The children of `of` still live, by address.
fn children(t: &Stores, of: TaskId) -> Vec<TaskSpec> {
    let mut children: Vec<TaskSpec> = t.store.inspect(|s| {
        s.tasks
            .values()
            .filter_map(|task| task.spec.clone())
            .filter(|spec| spec.parent == Some(of))
            .collect()
    });
    children.sort_by(|a, b| a.url.cmp(&b.url));
    children
}

/// Ends `child`, collected at its address with an artifact of each of `formats`: its route planned
/// (unless it was), its step won, and the child ended at its next pick, as its planner ends it.
async fn collect(t: &Stores, intake: &Intake, child: &TaskSpec, formats: &[Format]) {
    let read = t.picked(child.id).await;
    if read.task.as_ref().unwrap().plan.is_none() {
        assert_eq!(intake.handle(&read).await.unwrap(), Handled::Removed);
    }
    let mut start = TaskStore::step_start(&*t.store, child.id, 0).await.unwrap();
    let plan = start.plan.as_mut().unwrap();
    plan.steps[0].work = Assignment {
        own: formats.to_vec(),
        conversions: Vec::new(),
    };
    let mut won = step_record(child, plan.step(0).unwrap(), None);
    won.artifacts = formats.iter().map(|f| artifact(child.id, f)).collect();
    won.document = None;
    t.tasks.step_finished(&start, &won, 1).await.unwrap();
    intake.handle(&t.picked(child.id).await).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_crawls_first_pick_makes_its_start_page_a_child_and_chooses_no_route() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    t.make(made(TaskTypeSpec::Crawl(crawl_of(10, 2, SitemapUse::Skip))))
        .await;
    assert_eq!(
        intake.handle(&t.picked(PARENT).await).await.unwrap(),
        Handled::Removed
    );
    assert_eq!(planner.calls.load(Ordering::SeqCst), 0, "no route chosen");
    let children = children(&t, PARENT);
    let [child] = children.as_slice() else {
        panic!("its start page alone: {children:?}");
    };
    assert_eq!(child.url.as_deref(), Some("https://example.com/"));
    assert!(t.records.has(child.id), "its row made first");
    assert_eq!(
        t.pool.open_len(pool::TASKS),
        1,
        "the child to plan; the parent taken out by its turn"
    );
    t.store.inspect(|s| {
        let parent = &s.tasks[&PARENT];
        assert_eq!(parent.status, Some(LiveState::Running));
        assert!(parent.plan.as_ref().unwrap().steps.is_empty());
    });
}

#[tokio::test(start_paused = true)]
async fn a_childs_end_hands_its_parent_back_which_asks_the_pages_it_links() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    t.make(made(TaskTypeSpec::Crawl(crawl_of(10, 2, SitemapUse::Skip))))
        .await;
    intake.handle(&t.picked(PARENT).await).await.unwrap();
    let start = children(&t, PARENT).remove(0);
    t.files.put(
        &key_of(start.id, &LINKS),
        links_body(vec![
            link("https://example.com/a", "A", &[]),
            link("https://example.com/b", "B", &[]),
        ]),
    );
    collect(&t, &intake, &start, &[TEXT, LINKS]).await;
    assert!(!t.live(start.id), "the child stored");
    let read = t.picked(PARENT).await;
    assert_eq!(read.task.as_ref().unwrap().child_ends.len(), 1);
    assert_eq!(intake.handle(&read).await.unwrap(), Handled::Removed);
    let urls: Vec<String> = children(&t, PARENT)
        .into_iter()
        .filter_map(|c| c.url)
        .collect();
    assert_eq!(urls, ["https://example.com/a", "https://example.com/b"]);
    // The turn marked the end heard.
    let read = t.picked(PARENT).await;
    assert!(read.task.unwrap().child_ends.is_empty());
}

/// A child's end that comes while its parent's turn is weighed does not throw the turn away: the
/// children it makes are live (no row left behind), and the end that came since stays for the next
/// turn, the parent offered again.
#[tokio::test(start_paused = true)]
async fn a_childs_end_during_a_turn_is_kept_for_the_next_and_the_turn_stands() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    t.make(made(TaskTypeSpec::Crawl(crawl_of(10, 2, SitemapUse::Skip))))
        .await;
    intake.handle(&t.picked(PARENT).await).await.unwrap();
    let start = children(&t, PARENT).remove(0);
    t.files.put(
        &key_of(start.id, &LINKS),
        links_body(vec![
            link("https://example.com/a", "A", &[]),
            link("https://example.com/b", "B", &[]),
        ]),
    );
    collect(&t, &intake, &start, &[TEXT, LINKS]).await;
    intake.handle(&t.picked(PARENT).await).await.unwrap();
    let pages = children(&t, PARENT);
    let [a, b] = pages.as_slice() else {
        panic!("the pages it links: {pages:?}");
    };
    t.files.put(
        &key_of(a.id, &LINKS),
        links_body(vec![link("https://example.com/c", "C", &[])]),
    );
    collect(&t, &intake, a, &[TEXT, LINKS]).await;
    let read = t.picked(PARENT).await;
    assert_eq!(read.task.as_ref().unwrap().child_ends.len(), 1);

    // Page b ends while the planner weighs what it read.
    collect(&t, &intake, b, &[TEXT, LINKS]).await;
    assert_eq!(intake.handle(&read).await.unwrap(), Handled::Removed);
    let made: Vec<TaskSpec> = children(&t, PARENT)
        .into_iter()
        .filter(|c| c.url.as_deref() == Some("https://example.com/c"))
        .collect();
    let [c] = made.as_slice() else {
        panic!("the page a links, made by the turn: {made:?}");
    };
    assert!(t.records.has(c.id), "its row, and it is live");
    let parent = t.picked(PARENT).await.task.unwrap();
    let kept: Vec<TaskId> = parent.child_ends.iter().map(|e| e.task_id).collect();
    assert_eq!(kept, [b.id], "the end the turn did not read");
    assert_eq!(
        t.pool.state_of(pool::TASKS, &PARENT.to_string()),
        ItemState::Open,
        "offered again for it"
    );
}

#[tokio::test(start_paused = true)]
async fn a_map_ends_with_its_list_its_closing_words_its_last_note() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    t.make(made(TaskTypeSpec::Map(map_of(100, SitemapUse::Skip))))
        .await;
    intake.handle(&t.picked(PARENT).await).await.unwrap();
    let start = children(&t, PARENT).remove(0);
    t.files.put(
        &key_of(start.id, &LINKS),
        links_body(vec![link("https://example.com/a", "A", &[])]),
    );
    collect(&t, &intake, &start, &[LINKS]).await;
    assert_eq!(
        intake.handle(&t.picked(PARENT).await).await.unwrap(),
        Handled::Removed
    );
    let held = t.records.held(PARENT).unwrap();
    assert_eq!(held.status(), Ended::Success);
    let [list] = held.artifacts() else {
        panic!("its list alone");
    };
    assert_eq!(list.format, MAP.format);
    assert!(t.files.get(&list.storage_key).is_some(), "its list stored");
    let written = t.records.written(PARENT).unwrap();
    assert_eq!(
        written.plan.unwrap().notes.last().map(String::as_str),
        Some("1 addresses listed")
    );
    assert!(!t.live(PARENT));
}

#[tokio::test(start_paused = true)]
async fn at_its_deadline_a_crawl_without_its_start_page_fails() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    t.make(made(TaskTypeSpec::Crawl(crawl_of(10, 2, SitemapUse::Skip))))
        .await;
    intake.handle(&t.picked(PARENT).await).await.unwrap();
    t.tasks
        .run_due(&TaskDue::Deadline { task: PARENT }, START_MS + 3)
        .await
        .unwrap();
    assert_eq!(
        intake.handle(&t.picked(PARENT).await).await.unwrap(),
        Handled::Removed
    );
    let held = t.records.held(PARENT).unwrap();
    assert_eq!(held.status(), Ended::Failed);
    let failure = held.failure().unwrap().0.clone();
    assert_eq!(
        failure.message,
        "the start page was not collected: its task's time ran out (600000 ms)"
    );
    assert_eq!(failure.reason, FailureReason::Timeout);
}

#[tokio::test(start_paused = true)]
async fn at_its_deadline_a_crawl_ends_and_its_children_still_open_run_on_as_scrapes() {
    let t = Stores::new();
    let planner = Arc::new(Fixed::default());
    let intake = t.intake(planner.clone());
    t.make(made(TaskTypeSpec::Crawl(crawl_of(10, 2, SitemapUse::Skip))))
        .await;
    intake.handle(&t.picked(PARENT).await).await.unwrap();
    let start = children(&t, PARENT).remove(0);
    t.files.put(
        &key_of(start.id, &LINKS),
        links_body(vec![
            link("https://example.com/a", "A", &[]),
            link("https://example.com/b", "B", &[]),
        ]),
    );
    collect(&t, &intake, &start, &[TEXT, LINKS]).await;
    intake.handle(&t.picked(PARENT).await).await.unwrap();
    let [a, b] = <[TaskSpec; 2]>::try_from(children(&t, PARENT)).unwrap();

    // Its deadline falls due with pages a and b still out.
    t.tasks
        .run_due(&TaskDue::Deadline { task: PARENT }, START_MS + 3)
        .await
        .unwrap();
    assert_eq!(
        intake.handle(&t.picked(PARENT).await).await.unwrap(),
        Handled::Removed
    );
    assert!(!t.live(PARENT), "stored and wiped");
    let held = t.records.held(PARENT).unwrap();
    assert_eq!((held.status(), pages(&held).len()), (Ended::Success, 1));
    let closing = "1 pages collected, 0 failed; stopped: its task's time ran out (600000 ms), 2 pages still out or not begun";
    let written = t.records.written(PARENT).unwrap();
    assert_eq!(
        written.plan.unwrap().notes.last().map(String::as_str),
        Some(closing)
    );

    // Its pages still out are left as they were, and each is planned at its pick as any scrape is.
    for page in [&a, &b] {
        let read = t.picked(page.id).await;
        let task = read.task.as_ref().unwrap();
        assert!(
            task.result.is_none() && task.plan.is_none(),
            "{:?}",
            page.url
        );
        assert_eq!(intake.handle(&read).await.unwrap(), Handled::Removed);
        assert!(t.live(page.id));
    }
    assert_eq!(
        planner.calls.load(Ordering::SeqCst),
        3,
        "a route chosen for the start page and for each"
    );

    // Page a is collected: it is stored as any scrape, and writes nothing into its crawl, stored
    // and wiped.
    collect(&t, &intake, &a, &a.formats).await;
    assert_eq!(t.records.held(a.id).unwrap().status(), Ended::Success);
    assert!(!t.live(a.id));
    assert!(!t.live(PARENT), "not made again");
    let held = t.records.held(PARENT).unwrap();
    assert_eq!(pages(&held).len(), 1, "its pages as it ended");
    assert!(t.live(b.id), "page b runs on");
}

/// A crawl's start page that replied at another address settles the scope there.
#[tokio::test(start_paused = true)]
async fn a_crawls_start_page_settles_the_scope_where_it_replied() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    t.make(made(TaskTypeSpec::Crawl(crawl_of(10, 2, SitemapUse::Skip))))
        .await;
    intake.handle(&t.picked(PARENT).await).await.unwrap();
    let start_page = children(&t, PARENT).remove(0);

    // Its light route wins at the address it was redirected to, making its formats itself.
    assert_eq!(
        intake.handle(&t.picked(start_page.id).await).await.unwrap(),
        Handled::Removed
    );
    let mut start = TaskStore::step_start(&*t.store, start_page.id, 0)
        .await
        .unwrap();
    let plan = start.plan.as_mut().unwrap();
    plan.steps[0].work = Assignment {
        own: start_page.formats.clone(),
        conversions: Vec::new(),
    };
    let mut won = step_record(&start_page, plan.step(0).unwrap(), None);
    won.url = "https://www.example.org/".into();
    won.artifacts = start_page
        .formats
        .iter()
        .map(|f| artifact(start_page.id, f))
        .collect();
    won.document = None;
    t.tasks.step_finished(&start, &won, 1).await.unwrap();
    t.files.put(
        &key_of(start_page.id, &LINKS),
        links_body(vec![
            link("https://www.example.org/a", "A", &[]),
            link("https://example.com/b", "B", &[]),
        ]),
    );
    intake.handle(&t.picked(start_page.id).await).await.unwrap();
    assert!(!t.live(start_page.id), "the start page stored");

    let read = t.picked(PARENT).await;
    let heard = &read.task.as_ref().unwrap().child_ends;
    assert_eq!(
        heard
            .iter()
            .map(|e| (e.task_id, e.replied_url.as_deref()))
            .collect::<Vec<_>>(),
        [(start_page.id, Some("https://www.example.org/"))]
    );
    assert_eq!(intake.handle(&read).await.unwrap(), Handled::Removed);
    let urls: Vec<String> = children(&t, PARENT)
        .into_iter()
        .filter_map(|c| c.url)
        .collect();
    assert_eq!(urls, ["https://www.example.org/a"]);
}

/// A store not reached is no fault of the turn: the parent is let go open, as read, to be picked
/// again at its next hand-back, never closed for it.
#[tokio::test(start_paused = true)]
async fn a_parent_whose_turn_cannot_reach_a_store_is_left_to_be_picked_again() {
    let t = Stores::new();
    let intake = t.intake(Arc::new(Fixed::default()));
    t.make(made(TaskTypeSpec::Crawl(crawl_of(10, 2, SitemapUse::Skip))))
        .await;
    t.records.down(true);
    assert_eq!(
        intake.settle(t.picked(PARENT).await).await,
        Handled::Removed
    );
    assert!(children(&t, PARENT).is_empty(), "no child made");
    assert!(t.records.held(PARENT).is_none(), "not ended");
    t.store
        .inspect(|s| assert!(s.tasks[&PARENT].result.is_none(), "not set to end"));
    assert_eq!(
        t.pool.state_of(pool::TASKS, &PARENT.to_string()),
        ItemState::Absent
    );

    // Postgres back, its next pick takes its turn.
    t.records.down(false);
    assert_eq!(
        intake.handle(&t.picked(PARENT).await).await.unwrap(),
        Handled::Removed
    );
    assert_eq!(children(&t, PARENT).len(), 1, "its start page");
}
