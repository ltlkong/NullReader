//! The API's model as JSON: the shapes the gateway answers with, read back into the same types.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

use super::*;
use crate::model::{
    Action, Artifact, Failure, FailureReason, Feature, Format, Means, ScraperKind, TaskEnd,
    TaskResult, TaskStatus,
};

/// `value` as JSON, which reads back into what it was.
fn json_of<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: &T) -> Value {
    let json = serde_json::to_value(value).unwrap();
    let read: T = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(&read, value);
    json
}

#[test]
fn a_request_carries_what_is_given_and_reads_back() {
    let request = ScrapeRequest {
        url: "example.com".into(),
        formats: vec![
            Format::from_static("text-a"),
            Format::from_static("picture-a"),
        ],
        sync: false,
        country: Some("DE".into()),
        actions: vec![
            Action::Click {
                selector: "#go".into(),
                optional: false,
            },
            Action::Wait { ms: 10 },
        ],
        selectors: std::collections::BTreeMap::new(),
    };
    json_of(&request);
    let bare = ScrapeRequest {
        url: "x.org".into(),
        formats: vec![],
        sync: true,
        country: None,
        actions: vec![],
        selectors: std::collections::BTreeMap::new(),
    };
    assert_eq!(json_of(&bare), json!({"url": "x.org", "sync": true}));
    // Strict: a field it does not name is refused, a time among them.
    for unknown in [
        json!({"url": "x.org", "engine": "a"}),
        json!({"url": "x.org", "timeout_ms": 5_000}),
    ] {
        assert!(serde_json::from_value::<ScrapeRequest>(unknown).is_err());
    }
}

#[test]
fn artifacts_are_keys_only() {
    let id = Uuid::now_v7();
    let result = TaskResult::Success {
        task_id: id,
        artifacts: vec![Artifact {
            format: Format::from_static("text-a"),
            storage_key: "a/20261129/t/0/text-a.txt".into(),
            size: 12,
            content_type: "text/plain; charset=utf-8".into(),
        }],
        scraper: Some(ScraperKind::from_static("light-a")),
        total_ms: 40,
        pages: Vec::new(),
        not_made: Vec::new(),
    };
    let view = TaskView::finished(result);
    assert_eq!(
        json_of(&view),
        json!({
            "task_id": id, "status": "success", "kind": "light-a", "total_ms": 40,
            "artifacts": [{
                "format": "text-a", "storage_key": "a/20261129/t/0/text-a.txt",
                "size": 12, "content_type": "text/plain; charset=utf-8"
            }]
        })
    );
    let text = view.artifact(&Format::from_static("text-a")).unwrap();
    assert_eq!(text.size, 12);
}

#[test]
fn failure_and_pending_shapes() {
    let id = Uuid::now_v7();
    let failed = TaskResult::Failed {
        task_id: id,
        total_ms: 9,
        cause: Failure::new(FailureReason::Blocked, "403"),
        ended: TaskEnd::Refused {
            scraper: ScraperKind::from_static("heavy-a"),
        },
    };
    let v = json_of(&TaskView::finished(failed));
    assert_eq!(
        v["error"],
        json!({"message": "403", "reason": "blocked", "blame": "site"})
    );
    assert_eq!(v["ended"], json!({"why": "refused", "kind": "heavy-a"}));
    let v = json_of(&TaskView::pending(id, TaskStatus::Running));
    assert_eq!(
        v,
        json!({"task_id": id, "status": "running", "artifacts": []})
    );
}

#[test]
fn a_page_no_rule_held_for_is_whole() {
    let verdict = |page| VerdictView {
        page,
        rule: None,
        vendor: None,
        check: None,
    };
    assert_eq!(json_of(&verdict(None)), json!({"page": "whole"}));
    assert_eq!(verdict(None).page_name(), "whole");
    let limited = verdict(Some(Means::RateLimited));
    assert_eq!(json_of(&limited), json!({"page": "rate_limited"}));
    assert_eq!(limited.page_name(), "rate_limited");
    let other = serde_json::from_value::<VerdictView>(json!({"page": "unheard-of"}));
    assert!(other.is_err());
}

#[test]
fn an_error_is_one_shape() {
    let error = ErrorBody {
        error: ErrorDetail {
            code: "not_found".into(),
            message: "no such task".into(),
            task_id: None,
        },
    };
    assert_eq!(
        json_of(&error),
        json!({"error": {"code": "not_found", "message": "no such task"}})
    );
}

#[test]
fn each_name_is_as_written() {
    let written = |value: Value, name: &str| assert_eq!(value, json!(name));
    for source in [Source::Live, Source::Stored] {
        written(json_of(&source), source.as_str());
    }
    for outcome in [Outcome::Succeeded, Outcome::Failed, Outcome::Canceled] {
        written(json_of(&outcome), outcome.as_str());
    }
    for state in [
        PendingState::Waiting,
        PendingState::Claimed,
        PendingState::Reporting,
        PendingState::Unknown,
    ] {
        written(json_of(&state), state.as_str());
    }
    for kind in [ProducerKind::Scraper, ProducerKind::Parser] {
        written(json_of(&kind), kind.as_str());
    }
    for feature in [
        Feature::Proxy,
        Feature::Session,
        Feature::Render,
        Feature::WarmPages,
    ] {
        written(serde_json::to_value(feature).unwrap(), feature.as_str());
    }
}

#[test]
fn a_crawl_and_a_map_take_their_defaults_and_refuse_a_field_they_do_not_name() {
    let crawl: CrawlRequest = serde_json::from_value(json!({"url": "https://a.example/"})).unwrap();
    assert_eq!((crawl.sync, crawl.limit, crawl.max_depth), (true, 10, 2));
    assert_eq!(
        (crawl.sitemap, crawl.include_subdomains, crawl.under),
        (crate::model::SitemapUse::Include, false, None)
    );
    assert!(crawl.formats.is_empty() && crawl.include.is_empty() && crawl.exclude.is_empty());
    assert!(!crawl.ignore_robots);
    let ignoring: CrawlRequest =
        serde_json::from_value(json!({"url": "https://a.example/", "ignore_robots": true}))
            .unwrap();
    assert!(ignoring.ignore_robots);
    let map: MapRequest = serde_json::from_value(json!({
        "url": "https://a.example/", "sitemap": "only", "search": "docs"
    }))
    .unwrap();
    assert_eq!(
        (map.limit, map.sitemap),
        (5_000, crate::model::SitemapUse::Only)
    );
    for unknown in [
        json!({"url": "https://a.example/", "depth": 3}),
        json!({"url": "https://a.example/", "formats": ["text-a"], "max_depth": 1, "search": "x"}),
        json!({"url": "https://a.example/", "timeout_ms": 60_000}),
    ] {
        assert!(serde_json::from_value::<CrawlRequest>(unknown).is_err());
    }
    for unknown in [
        json!({"url": "https://a.example/", "max_depth": 1}),
        json!({"url": "https://a.example/", "ignore_robots": true}),
        json!({"url": "https://a.example/", "timeout_ms": 60_000}),
    ] {
        assert!(serde_json::from_value::<MapRequest>(unknown).is_err());
    }
}

#[test]
fn a_crawls_and_a_maps_bounds_are_refused_with_their_code_and_text() {
    let crawl = |fields: Value| {
        let mut body = json!({"url": "https://a.example/"});
        body.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        serde_json::from_value::<CrawlRequest>(body)
            .unwrap()
            .check()
    };
    assert_eq!(crawl(json!({})), Ok(()));
    let refused = crawl(json!({"limit": 1_001})).unwrap_err();
    assert_eq!(
        (refused.code(), refused.to_string().as_str()),
        (
            "invalid_limit",
            "limit must be between 1 and 1000 (got 1001)"
        )
    );
    let refused = crawl(json!({"exclude": vec!["/a"; 51]})).unwrap_err();
    assert_eq!(
        (refused.code(), refused.to_string().as_str()),
        (
            "invalid_patterns",
            "exclude holds 51 patterns, more than 50"
        )
    );
    let refused = crawl(json!({"include": ["/a", ""]})).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "include[1] is 0 characters long, not 1 to 1000"
    );

    let map = |fields: Value| {
        let mut body = json!({"url": "https://a.example/"});
        body.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        serde_json::from_value::<MapRequest>(body).unwrap().check()
    };
    assert_eq!(map(json!({"limit": 100_000, "search": " docs "})), Ok(()));
    let refused = map(json!({"limit": 0})).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "limit must be between 1 and 100000 (got 0)"
    );
    let refused = map(json!({"search": "   "})).unwrap_err();
    assert_eq!(
        (refused.code(), refused.to_string().as_str()),
        (
            "invalid_search",
            "search is 0 characters long once trimmed, not 1 to 200"
        )
    );
}

#[test]
fn a_search_takes_its_defaults_refuses_a_field_it_does_not_name_and_checks_its_bounds() {
    let search: SearchRequest = serde_json::from_value(json!({"query": "rust"})).unwrap();
    assert_eq!(
        (search.sync, search.limit, search.engine, search.country),
        (true, 10, None, None)
    );
    for unknown in [
        json!({"query": "rust", "url": "https://a.example/"}),
        json!({"query": "rust", "formats": ["text-a"]}),
        json!({"query": "rust", "page": 2}),
    ] {
        assert!(serde_json::from_value::<SearchRequest>(unknown).is_err());
    }
    let search = |fields: Value| {
        let mut body = json!({"query": "rust"});
        body.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        serde_json::from_value::<SearchRequest>(body)
            .unwrap()
            .check()
    };
    assert_eq!(search(json!({"limit": 50, "query": " rust "})), Ok(()));
    let refused = search(json!({"limit": 51})).unwrap_err();
    assert_eq!(
        (refused.code(), refused.to_string().as_str()),
        ("invalid_limit", "limit must be between 1 and 50 (got 51)")
    );
    let refused = search(json!({"query": "  "})).unwrap_err();
    assert_eq!(
        (refused.code(), refused.to_string().as_str()),
        (
            "invalid_query",
            "query is 0 characters long once trimmed, not 1 to 500"
        )
    );
    assert!(search(json!({"query": "a".repeat(501)})).is_err());
}

#[test]
fn a_page_names_its_next_and_null_on_the_last() {
    let summary = TaskSummary {
        task_id: Uuid::from_u128(2),
        task_type: crate::model::TaskType::Crawl,
        url: "example.com".into(),
        parent_id: None,
        status: TaskStatus::Todo,
        created_at_ms: 1_790_000_000_000,
        finished_at_ms: None,
        total_ms: None,
        error: None,
        ended: None,
    };
    let page = Page {
        items: vec![summary.clone()],
        next: Some(Uuid::from_u128(2).to_string()),
    };
    assert_eq!(
        json_of(&page),
        json!({
            "items": [{
                "task_id": Uuid::from_u128(2).to_string(),
                "type": "crawl",
                "url": "example.com",
                "status": "todo",
                "created_at_ms": 1_790_000_000_000_u64,
            }],
            "next": Uuid::from_u128(2).to_string(),
        })
    );
    let last = Page {
        items: vec![TaskSummary {
            parent_id: Some(Uuid::from_u128(1)),
            status: TaskStatus::Failed,
            finished_at_ms: Some(1_790_000_001_000),
            total_ms: Some(1_000),
            error: Some(FailureView::from(Failure::new(
                FailureReason::Blocked,
                "403",
            ))),
            ..summary
        }],
        next: None,
    };
    let json = json_of(&last);
    assert_eq!(json["next"], Value::Null, "said, not left out");
    assert_eq!(
        json["items"][0]["parent_id"],
        Uuid::from_u128(1).to_string()
    );
    assert_eq!(json["items"][0]["error"]["reason"], "blocked");
}

#[test]
fn a_page_query_asks_the_default_and_refuses_outside_its_range() {
    let asked = |limit| PageQuery { limit, after: None }.size();
    assert_eq!(asked(None), Some(PAGE_LIMIT_DEFAULT));
    assert_eq!(asked(Some(1)), Some(1));
    assert_eq!(asked(Some(PAGE_LIMIT_MOST)), Some(PAGE_LIMIT_MOST));
    assert_eq!(asked(Some(0)), None);
    assert_eq!(asked(Some(PAGE_LIMIT_MOST + 1)), None);
}
