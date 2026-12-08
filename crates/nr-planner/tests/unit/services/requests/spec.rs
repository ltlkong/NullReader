use nr_shared::api::ScrapeRequest;
use nr_shared::model::{CountryChoice, TaskType, UrlPlace};
use uuid::Uuid;

use super::*;
use crate::config::Deadlines;
use crate::helpers::validation::{Limits, validate};
use crate::services::requests::parents::{self, Checking};
use crate::services::search::apis::SearchApis;
use crate::services::search::sample::VALUES_HELD;
use crate::services::site_walk::sample::{LINKS_HELD, SITEMAP_HELD};

/// The times the tests' deployment gives each type of task.
const DEADLINES: Deadlines = Deadlines {
    scrape: 5_000,
    crawl: 600_000,
    map: 900_000,
    search: 60_000,
    batch: 700_000,
    parse: 60_000,
};

/// The tests' deployment's limits: [`DEADLINES`], and a scrape that names none takes a page
/// stored a minute ago.
const LIMITS: Limits = Limits {
    deadlines: DEADLINES,
    default_formats: Vec::new(),
    max_age_most_ms: 7 * 24 * 3_600_000,
    default_max_age_ms: 60_000,
};

fn valid(body: serde_json::Value) -> ValidRequest {
    let req: ScrapeRequest = serde_json::from_value(body).unwrap();
    let limits = Limits {
        default_formats: vec![nr_shared::model::Format::from_static("text-a")],
        ..Limits::default()
    };
    validate(req, &limits, false, &nr_testing::site::PassThrough).unwrap()
}

/// The exits serve the US alone.
fn us(country: Country) -> bool {
    country == "US"
}

#[test]
fn sync_spec_replies_to_instance() {
    let id = Uuid::from_u128(1);
    let spec = build(
        id,
        valid(serde_json::json!({"url": "HTTPS://Example.com/x#a"})),
        1_000,
        &LIMITS,
        "planner-1",
        us,
        Country::from_static("US"),
    );
    assert_eq!(spec.id, id);
    assert_eq!(spec.url.as_deref(), Some("https://example.com/x"));
    assert_eq!(
        spec.original_url.as_deref(),
        Some("HTTPS://Example.com/x#a")
    );
    assert_eq!(spec.origin.as_deref(), Some("https://example.com"));
    assert_eq!(spec.deadline_at_ms, 6_000);
    assert_eq!(spec.created_at_ms, 1_000);
    assert_eq!(spec.reply_to.as_deref(), Some("planner-1"));
}

#[test]
fn async_spec_has_no_reply_channel() {
    let spec = build(
        Uuid::from_u128(2),
        valid(serde_json::json!({"url": "https://example.com", "sync": false})),
        0,
        &LIMITS,
        "planner-1",
        us,
        Country::from_static("US"),
    );
    assert!(spec.reply_to.is_none());
}

#[test]
fn the_task_carries_its_chosen_country() {
    let built = |body: serde_json::Value, served: &[&str]| {
        build(
            Uuid::from_u128(3),
            valid(body),
            0,
            &LIMITS,
            "planner-1",
            |c: Country| served.contains(&c.as_str()),
            Country::from_static("US"),
        )
    };
    let spec = built(
        serde_json::json!({"url": "https://shop.example.de/"}),
        &["US", "DE"],
    );
    assert_eq!(spec.country, "DE");
    assert_eq!(
        spec.country_chosen,
        CountryChoice::Url {
            place: UrlPlace::TopLevelDomain,
            written: "de".into()
        }
    );
    let spec = built(
        serde_json::json!({"url": "https://shop.example.de/"}),
        &["US"],
    );
    assert_eq!(spec.country, "US");
    assert_eq!(spec.country_chosen, CountryChoice::Default);
    let spec = built(
        serde_json::json!({"url": "https://shop.example.de/", "country": "jp"}),
        &["US", "DE"],
    );
    assert_eq!(spec.country, "JP", "as named, served or not");
    assert_eq!(spec.country_chosen, CountryChoice::Named);
}

#[test]
fn a_tasks_deadline_is_the_time_its_type_is_given() {
    let limits = Limits::default();
    let apis = SearchApis::default();
    let checking = Checking {
        limits: &limits,
        allow_private: false,
        cleaner: &nr_testing::site::PassThrough,
        links: &LINKS_HELD,
        sitemap: &SITEMAP_HELD,
        selected: &VALUES_HELD,
        apis: &apis,
    };
    let made_at = |req: ValidRequest| {
        build(
            Uuid::from_u128(4),
            req,
            2_000,
            &LIMITS,
            "planner-1",
            us,
            Country::from_static("US"),
        )
        .deadline_at_ms
    };
    let scrape = valid(serde_json::json!({"url": "https://example.com/"}));
    assert_eq!(made_at(scrape), 2_000 + 5_000);
    let body = serde_json::json!({"url": "https://example.com/", "formats": ["text-a"]});
    let crawl = parents::crawl(serde_json::from_value(body).unwrap(), &checking).unwrap();
    assert_eq!(made_at(crawl.request), 2_000 + 600_000);
    let map = parents::map(
        serde_json::from_value(serde_json::json!({"url": "https://example.com/"})).unwrap(),
        &checking,
    )
    .unwrap();
    assert_eq!(made_at(map.request), 2_000 + 900_000);
    let search = parents::search(
        serde_json::from_value(serde_json::json!({"query": "rust"})).unwrap(),
        &checking,
    )
    .unwrap();
    assert_eq!(made_at(search.request), 2_000 + 60_000);
    let batch = parents::batch(
        serde_json::from_value(
            serde_json::json!({"urls": ["https://example.com/"], "formats": ["text-a"]}),
        )
        .unwrap(),
        &checking,
    )
    .unwrap();
    assert_eq!(made_at(batch.request), 2_000 + 700_000);
    // The defaults: 30 s, 30 min, 30 min, 2 min and 30 min.
    let given = Deadlines::default();
    assert_eq!(
        [
            TaskType::Scrape,
            TaskType::Crawl,
            TaskType::Map,
            TaskType::Search,
            TaskType::Batch
        ]
        .map(|t| given.of(t)),
        [30_000, 1_800_000, 1_800_000, 120_000, 1_800_000]
    );

    // A scrape's, a crawl's, a map's or a batch's request naming its time sets its deadline.
    let timed = valid(serde_json::json!({"url": "https://example.com/", "timeout_ms": 1_234}));
    assert_eq!(made_at(timed), 2_000 + 1_234);
    let body = serde_json::json!({"url": "https://example.com/", "formats": ["text-a"], "timeout_ms": 3_600_000});
    let crawl = parents::crawl(serde_json::from_value(body).unwrap(), &checking).unwrap();
    assert_eq!(made_at(crawl.request), 2_000 + 3_600_000);
    let body = serde_json::json!({"url": "https://example.com/", "timeout_ms": 1});
    let map = parents::map(serde_json::from_value(body).unwrap(), &checking).unwrap();
    assert_eq!(made_at(map.request), 2_000 + 1);
    let body = serde_json::json!({"urls": ["https://example.com/"], "formats": ["text-a"], "timeout_ms": 45_000});
    let batch = parents::batch(serde_json::from_value(body).unwrap(), &checking).unwrap();
    assert_eq!(made_at(batch.request), 2_000 + 45_000);
}

#[test]
fn a_scrape_takes_the_stored_page_its_request_names_else_the_deployments_and_a_parent_none() {
    let built = |request: ValidRequest| {
        build(
            Uuid::from_u128(6),
            request,
            0,
            &LIMITS,
            "planner-1",
            us,
            Country::from_static("US"),
        )
    };
    let named = built(valid(
        serde_json::json!({"url": "https://example.com/", "max_age_ms": 5_000}),
    ));
    assert_eq!(named.max_age_ms, 5_000);
    let fresh = built(valid(
        serde_json::json!({"url": "https://example.com/", "max_age_ms": 0}),
    ));
    assert_eq!(fresh.max_age_ms, 0, "0 takes no stored page");
    let unnamed = built(valid(serde_json::json!({"url": "https://example.com/"})));
    assert_eq!(unnamed.max_age_ms, 60_000, "planner.default_max_age_ms");

    let (limits, apis) = (Limits::default(), SearchApis::default());
    let checking = Checking {
        limits: &limits,
        allow_private: false,
        cleaner: &nr_testing::site::PassThrough,
        links: &LINKS_HELD,
        sitemap: &SITEMAP_HELD,
        selected: &VALUES_HELD,
        apis: &apis,
    };
    let body = serde_json::json!({"url": "https://example.com/", "formats": ["text-a"]});
    let crawl = parents::crawl(serde_json::from_value(body).unwrap(), &checking).unwrap();
    assert_eq!(built(crawl.request).max_age_ms, 0, "a parent takes none");
}
