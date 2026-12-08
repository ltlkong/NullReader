//! A crawl's, a map's, a search's and a batch's requests checked, and what their children are asked for
//! matched to the producers running.

use nr_shared::model::Country;
use std::sync::Arc;

use nr_shared::model::{EngineClass, FormatSpec, SitemapUse};
use nr_shared::producer::Declaration;
use nr_testing::kinds::{heavy_b, light_a};
use nr_testing::site::PassThrough;
use serde_json::json;

use super::*;
use crate::services::parent::sample::TEXT;
use crate::services::search::apis::SearchApis;
use crate::services::search::sample::{StubApi, VALUES, VALUES_HELD};
use crate::services::site_walk::sample::{LINKS, LINKS_HELD, SITEMAP, SITEMAP_HELD};

/// What the running producers declare of the tests' formats.
const TEXT_OUT: FormatSpec = FormatSpec::new("page-text", "txt", "text/plain", true);
const LINKS_OUT: FormatSpec = FormatSpec::new("page-links", "json", "application/json", true);
const FILES_OUT: FormatSpec = FormatSpec::new("site-files", "json", "application/json", true);

fn limits() -> Limits {
    Limits {
        default_formats: vec![TEXT],
        ..Limits::default()
    }
}

/// No search API.
static NO_APIS: std::sync::LazyLock<SearchApis> = std::sync::LazyLock::new(SearchApis::default);

fn checking(limits: &Limits) -> Checking<'_> {
    with_apis(limits, &NO_APIS)
}

fn with_apis<'a>(limits: &'a Limits, apis: &'a SearchApis) -> Checking<'a> {
    Checking {
        limits,
        allow_private: false,
        cleaner: &PassThrough,
        links: &LINKS_HELD,
        sitemap: &SITEMAP_HELD,
        selected: &VALUES_HELD,
        apis,
    }
}

fn crawl_of(body: serde_json::Value) -> Result<Parent, ApiError> {
    crawl(serde_json::from_value(body).unwrap(), &checking(&limits()))
}

fn map_of(body: serde_json::Value) -> Result<Parent, ApiError> {
    map(serde_json::from_value(body).unwrap(), &checking(&limits()))
}

fn search_of(body: serde_json::Value) -> Result<Parent, ApiError> {
    search(serde_json::from_value(body).unwrap(), &checking(&limits()))
}

fn batch_of(body: serde_json::Value) -> Result<Parent, ApiError> {
    batch(serde_json::from_value(body).unwrap(), &checking(&limits()))
}

/// `planner.ladder` of the tests: the light scraper alone.
fn ladder() -> Ladder {
    Ladder(vec![light_a()])
}

/// `planner.files_kind` of the tests: the light scraper, which reads the sitemap files too.
fn files_kind() -> FileKind {
    FileKind::new(SITEMAP_HELD.clone(), light_a())
}

/// A light scraper making `outputs` itself.
fn running(outputs: Vec<FormatSpec>) -> Snapshot {
    let mut snapshot = Snapshot::default();
    snapshot.scrapers.insert(
        light_a(),
        Declaration::scraper(
            EngineClass::Light,
            Vec::new(),
            vec![nr_testing::formats::PAGE],
            outputs,
        ),
    );
    snapshot
}

#[test]
fn a_crawl_is_checked_with_its_defaults() {
    let parent = crawl_of(json!({"url": "https://Example.com/docs/#intro"})).unwrap();
    let request = parent.request;
    assert_eq!(request.url.url, "https://example.com/docs/");
    assert_eq!(request.original_url, "https://Example.com/docs/#intro");
    assert_eq!(request.formats, [TEXT]);
    assert!(request.sync);
    assert!(request.actions.is_empty() && request.selectors.is_empty());
    let TaskTypeSpec::Crawl(spec) = request.type_spec else {
        panic!("no crawl");
    };
    assert_eq!((spec.limit, spec.max_depth), (10, 2));
    assert_eq!(spec.reach.sitemap, SitemapUse::Include);
    assert_eq!(spec.reach.under, None);
    assert!(!spec.ignore_robots);
    // Its pages are asked for their links too, and its sitemaps read.
    assert_eq!(parent.pages, [TEXT, LINKS]);
    assert_eq!(parent.files, Some(SITEMAP));
}

#[test]
fn its_fields_out_of_bounds_are_refused_first() {
    let err = crawl_of(json!({"url": "not an address", "limit": 0})).unwrap_err();
    assert_eq!(err.code, "invalid_limit");
}

#[test]
fn its_address_is_cleaned_as_a_scrapes() {
    assert_eq!(
        crawl_of(json!({"url": "example.com"})).unwrap_err().code,
        "invalid_url"
    );
    assert_eq!(
        crawl_of(json!({"url": "http://localhost/"}))
            .unwrap_err()
            .code,
        "forbidden_host"
    );
    assert_eq!(
        map_of(json!({"url": "https://example.com/", "country": "usa"}))
            .unwrap_err()
            .code,
        "invalid_country"
    );
}

#[test]
fn under_is_the_start_or_a_level_above_it_the_levels_listed() {
    let ok = crawl_of(
        json!({"url": "https://example.com/docs/intro", "under": "https://www.example.com/docs/"}),
    )
    .unwrap();
    let TaskTypeSpec::Crawl(spec) = ok.request.type_spec else {
        panic!("no crawl");
    };
    assert_eq!(
        spec.reach.under.as_deref(),
        Some("https://www.example.com/docs/")
    );
    let err = crawl_of(
        json!({"url": "https://example.com/docs/intro", "under": "https://example.com/blog"}),
    )
    .unwrap_err();
    assert_eq!(err.code, "invalid_under");
    assert_eq!(
        err.message,
        "under is the start address itself or a level above it (for https://example.com/docs/intro: \
         https://example.com/docs/intro, https://example.com/docs, https://example.com/)"
    );
    let err = map_of(json!({"url": "https://example.com/", "under": "/docs"})).unwrap_err();
    assert_eq!(err.code, "invalid_under");
}

#[test]
fn a_pattern_that_does_not_compile_is_refused_saying_which_and_why() {
    let err =
        crawl_of(json!({"url": "https://example.com/", "include": ["^/docs/"], "exclude": ["("]}))
            .unwrap_err();
    assert_eq!(err.code, "invalid_patterns");
    assert!(
        err.message.starts_with("exclude[0] does not compile: "),
        "{}",
        err.message
    );
}

#[test]
fn a_crawl_of_its_start_alone_asks_no_links_and_reads_no_sitemap() {
    let parent = crawl_of(json!({
        "url": "https://example.com/", "max_depth": 0, "formats": ["page-links"], "ignore_robots": true
    }))
    .unwrap();
    // It asks the links format of its own: its pages are asked it once.
    assert_eq!(parent.pages, [LINKS]);
    assert_eq!(parent.files, None);
    let TaskTypeSpec::Crawl(spec) = &parent.request.type_spec else {
        panic!("no crawl");
    };
    assert!(spec.ignore_robots);
    // One that keeps to the site's robots.txt reads that file.
    let keeping = crawl_of(json!({"url": "https://example.com/", "max_depth": 0})).unwrap();
    assert_eq!(keeping.files, Some(SITEMAP));
}

#[test]
fn a_map_takes_no_formats_and_its_search_trimmed() {
    let parent =
        map_of(json!({"url": "https://example.com/", "search": "  guide ", "sitemap": "only"}))
            .unwrap();
    assert!(parent.request.formats.is_empty());
    let TaskTypeSpec::Map(spec) = &parent.request.type_spec else {
        panic!("no map");
    };
    assert_eq!(spec.search.as_deref(), Some("guide"));
    assert_eq!(spec.limit, 5_000);
    // With its sitemaps alone, no page is asked for.
    assert!(parent.pages.is_empty());
    assert_eq!(parent.files, Some(SITEMAP));
    let err = map_of(json!({"url": "https://example.com/", "search": "   "})).unwrap_err();
    assert_eq!(err.code, "invalid_search");
}

#[test]
fn what_its_children_are_asked_for_must_be_served_now() {
    let crawl = crawl_of(json!({"url": "https://example.com/"})).unwrap();
    assert_eq!(
        crawl
            .served(&Snapshot::default(), &files_kind(), &ladder())
            .unwrap_err()
            .code,
        "no_scrapers"
    );
    let pages = running(vec![TEXT_OUT, LINKS_OUT]);
    let err = crawl.served(&pages, &files_kind(), &ladder()).unwrap_err();
    assert_eq!(err.code, "format_unavailable");
    assert!(err.message.contains("site-files"), "{}", err.message);
    let every = running(vec![TEXT_OUT, LINKS_OUT, FILES_OUT]);
    crawl.served(&every, &files_kind(), &ladder()).unwrap();
    let skip =
        crawl_of(json!({"url": "https://example.com/", "sitemap": "skip", "ignore_robots": true}))
            .unwrap();
    skip.served(&pages, &files_kind(), &ladder()).unwrap();
    // Reading no sitemap, it still reads the site's robots.txt.
    let skip = crawl_of(json!({"url": "https://example.com/", "sitemap": "skip"})).unwrap();
    assert_eq!(
        skip.served(&pages, &files_kind(), &ladder())
            .unwrap_err()
            .code,
        "format_unavailable"
    );
}

/// A parent's files go to the file kind alone, its pages to the ladder's kinds alone.
#[test]
fn its_children_are_checked_by_the_kinds_they_are_planned_by() {
    let crawl = crawl_of(json!({"url": "https://example.com/"})).unwrap();
    let every = running(vec![TEXT_OUT, LINKS_OUT, FILES_OUT]);
    let elsewhere = FileKind::new(SITEMAP_HELD.clone(), heavy_b());
    let err = crawl.served(&every, &elsewhere, &ladder()).unwrap_err();
    assert_eq!(err.code, "no_scrapers");
    assert!(
        err.message.contains("planner.files_kind"),
        "{}",
        err.message
    );
    let err = crawl
        .served(&every, &files_kind(), &Ladder(vec![heavy_b()]))
        .unwrap_err();
    assert_eq!(err.code, "no_scrapers");
    assert!(err.message.contains("planner.ladder"), "{}", err.message);
}

#[test]
fn a_search_reads_bing_by_default_its_query_trimmed_its_pages_asked_the_selected_format() {
    let parent = search_of(json!({"query": "  rust lang ", "limit": 20})).unwrap();
    let request = parent.request;
    let TaskTypeSpec::Search(spec) = &request.type_spec else {
        panic!("no search");
    };
    assert_eq!(
        (spec.query.as_str(), spec.engine.as_str(), spec.limit),
        ("rust lang", "bing", 20)
    );
    // Its address is its engine's first result page.
    assert_eq!(
        request.url.url,
        "https://www.bing.com/search?first=1&q=rust+lang"
    );
    assert!(request.formats.is_empty() && request.selectors.is_empty());
    assert_eq!(parent.pages, [VALUES]);
    assert_eq!(parent.files, None);
    let parent = search_of(json!({"query": "rust", "engine": "duckduckgo"})).unwrap();
    assert_eq!(
        parent.request.url.url,
        "https://html.duckduckgo.com/html/?q=rust"
    );
}

#[test]
fn a_search_of_an_engine_not_known_or_out_of_bounds_is_refused() {
    let err = search_of(json!({"query": "rust", "engine": "google"})).unwrap_err();
    assert_eq!(err.code, "invalid_engine");
    assert_eq!(
        err.message,
        "engine google is none this deployment knows (bing, duckduckgo)"
    );
    assert_eq!(
        search_of(json!({"query": " "})).unwrap_err().code,
        "invalid_query"
    );
    assert_eq!(
        search_of(json!({"query": "rust", "limit": 51}))
            .unwrap_err()
            .code,
        "invalid_limit"
    );
    assert_eq!(
        search_of(json!({"query": "rust", "country": "usa"}))
            .unwrap_err()
            .code,
        "invalid_country"
    );
}

#[test]
fn a_search_may_name_a_registered_search_api_which_asks_no_page() {
    let limits = limits();
    let apis =
        SearchApis::new([StubApi::answering(Vec::new()) as Arc<dyn search::apis::SearchApi>]);
    let checking = with_apis(&limits, &apis);
    let body = json!({"query": "rust", "engine": "stub"});
    let parent = search(serde_json::from_value(body).unwrap(), &checking).unwrap();
    assert!(parent.pages.is_empty() && parent.files.is_none());
    assert_eq!(parent.request.url.url, "");
    let err = search(
        serde_json::from_value(json!({"query": "rust", "engine": "other"})).unwrap(),
        &checking,
    )
    .unwrap_err();
    assert_eq!(
        err.message,
        "engine other is none this deployment knows (bing, duckduckgo, stub)"
    );
    // Asking no page, it is served whatever runs.
    parent
        .served(&Snapshot::default(), &files_kind(), &ladder())
        .unwrap();
}

#[test]
fn a_batch_is_made_of_its_first_address_asking_a_scrapes_fields() {
    let parent = batch_of(json!({
        "urls": ["https://Example.com/a#x", "https://example.org/b"],
        "actions": [{"type": "wait", "ms": 10}],
        "selectors": {"title": {"css": "h1"}},
        "sync": false,
        "country": "de",
        "timeout_ms": 90_000
    }))
    .unwrap();
    let request = &parent.request;
    assert_eq!(request.url.url, "https://example.com/a");
    assert_eq!(request.original_url, "https://Example.com/a#x");
    assert_eq!(request.formats, [TEXT], "the deployment's default");
    assert_eq!(request.actions.len(), 1);
    assert!(request.selectors.contains_key("title"));
    assert_eq!(request.country.as_ref().map(Country::as_str), Some("DE"));
    assert_eq!(request.timeout_ms, Some(90_000));
    assert!(!request.sync);
    let TaskTypeSpec::Batch(spec) = &request.type_spec else {
        panic!("no batch");
    };
    let urls: Vec<(&str, &str, &str)> = spec
        .urls
        .iter()
        .map(|url| (url.sent.as_str(), url.url.as_str(), url.origin.as_str()))
        .collect();
    assert_eq!(
        urls,
        [
            (
                "https://Example.com/a#x",
                "https://example.com/a",
                "https://example.com"
            ),
            (
                "https://example.org/b",
                "https://example.org/b",
                "https://example.org"
            ),
        ],
        "as sent and as cleaned, once"
    );
    assert_eq!(parent.pages, [TEXT]);
    assert_eq!(parent.files, None);
}

#[test]
fn a_batchs_bad_addresses_are_refused_together_each_named_with_why() {
    let err = batch_of(json!({
        "urls": ["https://example.com/", "example.org", "https://example.net/", "http://localhost/"]
    }))
    .unwrap_err();
    assert_eq!(err.code, "invalid_urls");
    assert!(
        err.message.starts_with("urls[1] (example.org): "),
        "{}",
        err.message
    );
    assert!(
        err.message
            .contains("; urls[3] (http://localhost/): host is not publicly routable"),
        "{}",
        err.message
    );
    assert!(!err.message.contains("urls[0]") && !err.message.contains("urls[2]"));
    // Its first address alone bad is refused the same way.
    let err = batch_of(json!({"urls": ["nope", "https://example.com/"]})).unwrap_err();
    assert_eq!(err.code, "invalid_urls");
    assert!(
        err.message.starts_with("urls[0] (nope): "),
        "{}",
        err.message
    );
}

#[test]
fn a_batchs_count_time_and_page_fields_are_checked_as_their_bounds_and_a_scrapes_say() {
    let err = batch_of(json!({"urls": []})).unwrap_err();
    assert_eq!(
        (err.code, err.message.as_str()),
        ("invalid_urls", "urls holds 0 addresses, not 1 to 1000")
    );
    let many: Vec<String> = (0..1_001)
        .map(|n| format!("https://example.com/{n}"))
        .collect();
    assert_eq!(
        batch_of(json!({"urls": many})).unwrap_err().code,
        "invalid_urls"
    );
    let err = batch_of(json!({"urls": ["https://example.com/"], "timeout_ms": 0})).unwrap_err();
    assert_eq!(
        (err.code, err.message.as_str()),
        (
            "invalid_timeout",
            "timeout_ms must be between 1 and 3600000 (got 0)"
        )
    );
    let err = batch_of(json!({
        "urls": ["https://example.com/"],
        "selectors": {"title": {"css": "h1", "capture": "nowhere"}}
    }))
    .unwrap_err();
    assert_eq!(err.code, "invalid_selectors");
    let err = batch_of(json!({"urls": ["https://example.com/"], "country": "usa"})).unwrap_err();
    assert_eq!(err.code, "invalid_country");
    assert!(
        serde_json::from_value::<BatchScrapeRequest>(json!({"url": "https://example.com/"}))
            .is_err(),
        "strict: a field it does not name is refused"
    );
}

#[test]
fn a_batchs_pages_and_the_verbs_of_their_actions_must_be_served_now() {
    let plain = batch_of(json!({"urls": ["https://example.com/"]})).unwrap();
    plain
        .served(&running(vec![TEXT_OUT]), &files_kind(), &ladder())
        .unwrap();
    let acting = batch_of(json!({
        "urls": ["https://example.com/"],
        "actions": [{"type": "click", "selector": "#go"}]
    }))
    .unwrap();
    assert!(
        acting
            .served(&running(vec![TEXT_OUT]), &files_kind(), &ladder())
            .is_err(),
        "no running kind clicks"
    );
}
