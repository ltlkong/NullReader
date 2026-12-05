//! The template service over the in-process store.

use std::time::Duration;

use nr_shared::templates::{MERGED_KEPT_MS, ONE_PAGE_KEPT_MS, file};
use nr_testing::templates::MemoryTemplateStore;
use url_templates::{AddressShape, Template};

use super::*;

const ORIGIN: &str = "https://forum.example";

/// When the tests start.
const NOW: u64 = 1_700_000_000_000;

/// A forum thread's page at `path` by itself: 400 tag paths of its kind's and 90 of its own.
fn thread(path: &str, seed: u32) -> Template {
    let mut paths: Vec<u32> = (0..400)
        .chain((0..90).map(|n| 1_000_000 + seed * 1_000 + n))
        .collect();
    paths.sort_unstable();
    let shape = AddressShape::of(&Url::parse(&format!("{ORIGIN}{path}")).unwrap());
    Template {
        segments: shape.segments.into_iter().map(Some).collect(),
        names: shape.names,
        fingerprint: paths,
        pages: 1,
    }
}

fn service(store: Arc<MemoryTemplateStore>, clock: Clock) -> HeldTemplates {
    HeldTemplates::new(store, clock, 1 << 24)
}

/// A thread's page delivered and filed by a scraper.
async fn filed(store: &MemoryTemplateStore, clock: &Clock, path: &str, seed: u32) {
    file(store, ORIGIN, &thread(path, seed), clock.now_ms())
        .await
        .unwrap();
}

/// Planning reads the store once per origin and then matches in memory, kept by the filings heard.
#[tokio::test(start_paused = true)]
async fn held_templates_are_matched_without_reading_and_kept_by_the_filings_heard() {
    let store = Arc::new(MemoryTemplateStore::default());
    let clock = Clock::simulated(NOW);
    let planner = service(store.clone(), clock);
    planner.follow(CancellationToken::new()).await;
    let url = format!("{ORIGIN}/r/rust/comments/1zzz/a_new_one/");
    assert_eq!(planner.match_url(ORIGIN, &url).await.unwrap(), None);
    assert_eq!(planner.match_url(ORIGIN, &url).await.unwrap(), None);
    let reads = store.reads();

    filed(&store, &clock, "/r/jobs/comments/1abc/a_title/", 1).await;
    let first = format!("{ORIGIN}/r/jobs/comments/1abc/a_title/");
    assert!(
        planner.match_url(ORIGIN, &first).await.unwrap().is_some(),
        "a page by itself is its own address's template"
    );
    assert_eq!(planner.match_url(ORIGIN, &url).await.unwrap(), None);
    filed(&store, &clock, "/r/campus/comments/1abd/another/", 2).await;
    filed(&store, &clock, "/r/jobsearch/comments/1abe/third/", 3).await;
    let reads_filing = store.reads() - reads;
    let id = planner.match_url(ORIGIN, &url).await.unwrap();
    let held = store.read(ORIGIN).await.unwrap();
    assert_eq!(id.as_ref(), Some(&held.templates[0].id), "heard, not read");
    assert_eq!(
        store.reads(),
        reads + reads_filing + 1,
        "only the test's read"
    );
    assert_eq!(
        planner
            .match_url(ORIGIN, &format!("{ORIGIN}/r/rust/"))
            .await
            .unwrap(),
        None,
        "a listing is no thread"
    );
}

/// Each template held is passed over once its own keep ends, as the store lets it go.
#[tokio::test(start_paused = true)]
async fn a_template_whose_keep_ended_is_passed_over() {
    let store = Arc::new(MemoryTemplateStore::default());
    let clock = Clock::simulated(NOW);
    let planner = service(store.clone(), clock);
    planner.follow(CancellationToken::new()).await;
    filed(&store, &clock, "/r/a/comments/1/x/", 1).await;
    filed(&store, &clock, "/r/b/comments/2/y/", 2).await;
    let listing = "/r/c/";
    file(
        &*store,
        ORIGIN,
        &Template {
            segments: vec![Some("r".into()), Some("c".into()), Some(String::new())],
            names: Vec::new(),
            fingerprint: vec![7, 8, 9],
            pages: 1,
        },
        clock.now_ms(),
    )
    .await
    .unwrap();
    let thread_url = format!("{ORIGIN}/r/c/comments/3/z/");
    let listing_url = format!("{ORIGIN}{listing}");
    assert!(
        planner
            .match_url(ORIGIN, &thread_url)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        planner
            .match_url(ORIGIN, &listing_url)
            .await
            .unwrap()
            .is_some()
    );
    let reads = store.reads();

    tokio::time::advance(Duration::from_millis(ONE_PAGE_KEPT_MS - 1)).await;
    assert!(
        planner
            .match_url(ORIGIN, &listing_url)
            .await
            .unwrap()
            .is_some()
    );
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_eq!(
        planner.match_url(ORIGIN, &listing_url).await.unwrap(),
        None,
        "the page's own template, a day on"
    );
    assert!(
        planner
            .match_url(ORIGIN, &thread_url)
            .await
            .unwrap()
            .is_some(),
        "the merged one is still kept"
    );
    assert_eq!(store.reads(), reads, "passed over in memory, not read");
    // A thread filed renews the threads' template.
    filed(&store, &clock, "/r/d/comments/4/w/", 3).await;
    tokio::time::advance(Duration::from_millis(MERGED_KEPT_MS - 1)).await;
    assert!(
        planner
            .match_url(ORIGIN, &thread_url)
            .await
            .unwrap()
            .is_some()
    );
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_eq!(planner.match_url(ORIGIN, &thread_url).await.unwrap(), None);
}

/// Once every template held of an origin has ended, the store's hash has gone with its version.
#[tokio::test(start_paused = true)]
async fn an_origin_whose_templates_all_ended_is_read_again() {
    let store = Arc::new(MemoryTemplateStore::default());
    let clock = Clock::simulated(NOW);
    filed(&store, &clock, "/r/a/comments/1/x/", 1).await;
    filed(&store, &clock, "/r/b/comments/2/y/", 2).await;
    let planner = service(store.clone(), clock);
    planner.follow(CancellationToken::new()).await;
    let url = format!("{ORIGIN}/r/c/comments/3/z/");
    assert!(planner.match_url(ORIGIN, &url).await.unwrap().is_some());
    let reads = store.reads();

    tokio::time::advance(Duration::from_millis(MERGED_KEPT_MS)).await;
    store.forget(ORIGIN);
    assert_eq!(planner.match_url(ORIGIN, &url).await.unwrap(), None);
    assert_eq!(store.reads(), reads + 1, "read again");
    filed(&store, &clock, "/r/a/comments/1/x/", 3).await;
    filed(&store, &clock, "/r/b/comments/2/y/", 4).await;
    assert!(
        planner.match_url(ORIGIN, &url).await.unwrap().is_some(),
        "the version begun again is heard"
    );
}

/// A filing heard after one this planner missed leaves what it held stale.
#[tokio::test(start_paused = true)]
async fn a_missed_filing_reads_the_origin_again() {
    let store = Arc::new(MemoryTemplateStore::default());
    let clock = Clock::simulated(NOW);
    let planner = service(store.clone(), clock);
    let url = format!("{ORIGIN}/r/c/comments/3/z/");
    assert_eq!(planner.match_url(ORIGIN, &url).await.unwrap(), None);
    // Filed while this planner heard nothing.
    filed(&store, &clock, "/r/a/comments/1/x/", 1).await;
    filed(&store, &clock, "/r/b/comments/2/y/", 2).await;
    planner.follow(CancellationToken::new()).await;
    filed(&store, &clock, "/r/d/comments/4/w/", 3).await;
    let reads = store.reads();
    assert!(planner.match_url(ORIGIN, &url).await.unwrap().is_some());
    assert_eq!(store.reads(), reads + 1, "read again");
}
