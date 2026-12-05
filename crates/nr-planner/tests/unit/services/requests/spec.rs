use nr_shared::api::ScrapeRequest;
use nr_shared::model::{CountryChoice, TaskType, UrlPlace};
use uuid::Uuid;

use super::*;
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
fn us(country: &str) -> bool {
    country == "US"
}

#[test]
fn sync_spec_replies_to_instance() {
    let id = Uuid::now_v7();
    let spec = build(
        id,
        valid(serde_json::json!({"url": "HTTPS://Example.com/x#a"})),
        1_000,
        &DEADLINES,
        "planner-1",
        us,
        "US",
    );
    assert_eq!(spec.id, id);
    assert_eq!(spec.url, "https://example.com/x");
    assert_eq!(spec.original_url, "HTTPS://Example.com/x#a");
    assert_eq!(spec.origin, "https://example.com");
    assert_eq!(spec.deadline_at_ms, 6_000);
    assert_eq!(spec.created_at_ms, 1_000);
    assert_eq!(spec.reply_to.as_deref(), Some("planner-1"));
}

#[test]
fn async_spec_has_no_reply_channel() {
    let spec = build(
        Uuid::now_v7(),
        valid(serde_json::json!({"url": "https://example.com", "sync": false})),
        0,
        &DEADLINES,
        "planner-1",
        us,
        "US",
    );
    assert!(spec.reply_to.is_none());
}

#[test]
fn the_task_carries_its_chosen_country() {
    let built = |body: serde_json::Value, served: &[&str]| {
        build(
            Uuid::now_v7(),
            valid(body),
            0,
            &DEADLINES,
            "planner-1",
            |c: &str| served.contains(&c),
            "US",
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
    let spec = built(serde_json::json!({"url": "https://shop.example.de/"}), &["US"]);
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
            Uuid::now_v7(),
            req,
            2_000,
            &DEADLINES,
            "planner-1",
            us,
            "US",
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
    // The defaults: 30 s, 30 min, 30 min and 2 min.
    let given = Deadlines::default();
    assert_eq!(
        [
            TaskType::Scrape,
            TaskType::Crawl,
            TaskType::Map,
            TaskType::Search
        ]
        .map(|t| given.of(t)),
        [30_000, 1_800_000, 1_800_000, 120_000]
    );
}
