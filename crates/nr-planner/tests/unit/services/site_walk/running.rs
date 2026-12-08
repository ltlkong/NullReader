//! A parent between its turns.

use nr_shared::model::{SitemapUse, TaskSpec, TaskTypeSpec};
use uuid::Uuid;

use super::*;
use crate::services::parent::sample::{TEXT, collected, failed, key_of, parent};
use crate::services::site_walk::sample::{LINKS, SITEMAP, crawl_of, map_of, rules};
use crate::services::site_walk::sitemaps::FileRead;

/// Ids given out in order, from 100.
fn ids() -> impl FnMut() -> TaskId {
    let mut next = 100;
    move || {
        next += 1;
        Uuid::from_u128(next)
    }
}

/// The parent as it begins, going on: its state and its first children.
fn begin(rules: &Rules<'_>, new_id: &mut dyn FnMut() -> TaskId) -> (Running, Vec<(TaskId, Ask)>) {
    let Decided::Goes(running, made) = Running::begin(rules, new_id).unwrap() else {
        panic!("over at once");
    };
    (running, made)
}

fn crawl() -> TaskSpec {
    parent(
        Uuid::from_u128(1),
        "https://example.com/",
        TaskTypeSpec::Crawl(crawl_of(10, 2, SitemapUse::Skip)),
    )
}

fn page(url: &str) -> LinkRead {
    LinkRead {
        url: url.to_owned(),
        text: String::new(),
        places: Vec::new(),
    }
}

#[test]
fn a_scrape_is_no_parent() {
    let spec = parent(
        Uuid::from_u128(1),
        "https://example.com/",
        TaskTypeSpec::Scrape,
    );
    let patterns = Patterns::default();
    let err = Running::begin(&rules(&spec, &patterns), &mut ids()).unwrap_err();
    assert!(matches!(err, ParentError::Kind));
}

#[test]
fn what_is_read_of_each_end_is_what_its_child_was_asked_for() {
    let spec = parent(
        Uuid::from_u128(1),
        "https://example.com/",
        TaskTypeSpec::Map(map_of(10, SitemapUse::Include)),
    );
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let (running, made) = begin(&rules, &mut ids());
    let id = |n: usize| made[n].0;
    let ends = [
        // robots.txt read, /sitemap.xml failed, the start page collected.
        collected(id(0), "https://example.com/robots.txt", None, &[SITEMAP]),
        failed(id(1), "https://example.com/sitemap.xml", "404"),
        collected(id(2), "https://example.com/", None, &[LINKS]),
        collected(Uuid::from_u128(7), "https://example.com/x", None, &[]),
    ];
    let pending = running.pending(&rules, &ends).unwrap();
    assert_eq!(pending[0], Pending::File(Ok(key_of(id(0), &SITEMAP))));
    assert!(matches!(&pending[1], Pending::File(Err(failure)) if failure.message == "404"));
    assert_eq!(pending[2], Pending::Page(Some(key_of(id(2), &LINKS))));
    assert_eq!(pending[3], Pending::Unknown);
}

/// A page whose links could not be made of what came (a reply that is no page) brings none.
#[test]
fn a_page_whose_links_were_not_made_brings_none() {
    let spec = crawl();
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let (running, made) = begin(&rules, &mut ids());
    let end = collected(made[0].0, "https://example.com/", None, &[TEXT]);
    assert_eq!(
        running.pending(&rules, &[end]).unwrap(),
        [Pending::Page(None)]
    );
}

/// A file read for its sitemap that succeeded without it gave nothing, and says why, as a page whose
/// links were not made brings none: it does not stop the parent.
#[test]
fn a_file_that_succeeded_without_the_artifact_asked_gave_nothing() {
    let spec = parent(
        Uuid::from_u128(1),
        "https://example.com/",
        TaskTypeSpec::Map(map_of(10, SitemapUse::Include)),
    );
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let (running, made) = begin(&rules, &mut ids());
    let end = collected(made[0].0, "https://example.com/robots.txt", None, &[TEXT]);
    let pending = running.pending(&rules, &[end]).unwrap();
    let [Pending::File(Err(failure))] = pending.as_slice() else {
        panic!("not a file that gave nothing: {pending:?}");
    };
    assert_eq!(failure.reason, FailureReason::NotMade);
    assert_eq!(
        failure.message,
        format!("its {SITEMAP} artifact was not made")
    );
}

#[test]
fn a_turn_takes_the_ends_in_order_and_asks_after_each() {
    let spec = crawl();
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let mut new_id = ids();
    let (running, made) = begin(&rules, &mut new_id);
    let start = collected(made[0].0, "https://example.com/", None, &[TEXT, LINKS]);
    let heard = [(
        start,
        Heard::Page(vec![
            page("https://example.com/a"),
            page("https://example.com/b"),
        ]),
    )];
    let Decided::Goes(running, asks) = running
        .turn(&rules, heard, None, &mut new_id, &mut Vec::new())
        .unwrap()
    else {
        panic!("over");
    };
    let asked: Vec<&str> = asks.iter().map(|(_, ask)| ask.addr.url.as_str()).collect();
    assert_eq!(asked, ["https://example.com/a", "https://example.com/b"]);
    // Kept as JSON and read back, it goes on as it was.
    let kept = serde_json::to_string(&running).unwrap();
    let running: Running = serde_json::from_str(&kept).unwrap();
    let end = collected(asks[0].0, "https://example.com/a", None, &[TEXT, LINKS]);
    let heard = [(end, Heard::Page(vec![page("https://example.com/c")]))];
    let Decided::Goes(_, asks) = running
        .turn(&rules, heard, None, &mut new_id, &mut Vec::new())
        .unwrap()
    else {
        panic!("over");
    };
    let asked: Vec<&str> = asks.iter().map(|(_, ask)| ask.addr.url.as_str()).collect();
    assert_eq!(asked, ["https://example.com/c"]);
    assert_eq!(asks[0].1.purpose, Purpose::Page(2));
    // Two links from the start: its links are not read.
    assert_eq!(asks[0].1.formats, [TEXT]);
}

#[test]
fn a_crawl_whose_start_page_failed_is_over_with_its_failure() {
    let spec = crawl();
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let mut new_id = ids();
    let (running, made) = begin(&rules, &mut new_id);
    let start = failed(made[0].0, "https://example.com/", "the site answered 503");
    let decided = running
        .turn(
            &rules,
            [(start, Heard::Page(Vec::new()))],
            None,
            &mut new_id,
            &mut Vec::new(),
        )
        .unwrap();
    let Decided::Over(Over::Failed(failure)) = decided else {
        panic!("not failed: {decided:?}");
    };
    assert_eq!(
        failure.message,
        "the start page was not collected: the site answered 503"
    );
}

#[test]
fn a_cut_turn_takes_what_came_and_asks_nothing() {
    let spec = crawl();
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let mut new_id = ids();
    let (running, made) = begin(&rules, &mut new_id);
    let start = collected(made[0].0, "https://example.com/", None, &[TEXT, LINKS]);
    let cut = Cut {
        why: "its task's time ran out (600000 ms)".to_owned(),
        reason: FailureReason::Timeout,
    };
    let heard = [(start, Heard::Page(vec![page("https://example.com/a")]))];
    let Decided::Over(Over::Delivered {
        delivered: Walked::Pages(pages),
        words,
    }) = running
        .turn(&rules, heard, Some(&cut), &mut new_id, &mut Vec::new())
        .unwrap()
    else {
        panic!("not delivered");
    };
    assert_eq!(pages.len(), 1);
    assert_eq!(
        words,
        "1 pages collected, 0 failed; stopped: its task's time ran out (600000 ms), \
         0 pages still out or not begun; 1 addresses found were not followed"
    );
}

/// A cut counts the pages still out, not the sitemap files open: a map at its deadline, its start
/// page and its robots.txt open, has one page still out.
#[test]
fn a_cut_counts_its_pages_still_out_not_its_files() {
    let spec = parent(
        Uuid::from_u128(1),
        "https://example.com/",
        TaskTypeSpec::Map(map_of(10, SitemapUse::Include)),
    );
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let mut new_id = ids();
    let (running, made) = begin(&rules, &mut new_id);
    // robots.txt, /sitemap.xml, then the start page.
    assert_eq!(made.len(), 3);
    assert_eq!(made[2].1.purpose, Purpose::Start);
    let sitemap = collected(
        made[1].0,
        "https://example.com/sitemap.xml",
        None,
        &[SITEMAP],
    );
    let read = FileRead {
        urls: vec!["https://example.com/a".to_owned()],
        ..FileRead::default()
    };
    let cut = Cut {
        why: "its task's time ran out (600000 ms)".to_owned(),
        reason: FailureReason::Timeout,
    };
    let heard = [(sitemap, Heard::File(FileEnd::Read(read)))];
    let Decided::Over(Over::Delivered { words, .. }) = running
        .turn(&rules, heard, Some(&cut), &mut new_id, &mut Vec::new())
        .unwrap()
    else {
        panic!("not delivered");
    };
    assert_eq!(
        words,
        "1 addresses listed, and the site has more; \
         its task's time ran out (600000 ms), 1 pages still out"
    );
}
