//! Proxy routes against a proxy store in memory.

use nr_shared::model::Country;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use nr_shared::model::{ExitPlace, GeoPoint, ProxyKind, ProxySeed};
use nr_shared::proxy_pool::{Probe, ProxyState, SeedMarks, SiteMark};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::router;
use crate::services::proxy_pool::ProxyService;
use nr_testing::proxy_pool::MemoryProxyStore;

const SECRET: &str = "s3cr3t-pw";

/// A seed after its first successful check.
fn checked(seed: ProxySeed) -> ProxyState {
    let probe = Probe {
        latency_ms: 120,
        download: Ok(1_000),
        exit_ip: Some("203.0.113.7".into()),
        place: Some(ExitPlace {
            country: Some(Country::from_static("DE")),
            timezone: Some("Europe/Berlin".into()),
            location: Some(GeoPoint {
                latitude: 52.52,
                longitude: 13.405,
            }),
        }),
    };
    ProxyState::new(seed).checked(Ok(probe), 1_764_417_600_000)
}

fn isp(id: &str, url: &str) -> ProxySeed {
    ProxySeed {
        id: id.into(),
        kind: ProxyKind::Isp,
        url: Some(url.into()),
        market: None,
        sticky_ms: None,
        group: Some("prov-us".into()),
    }
}

fn slowed_on_a() -> SeedMarks {
    SeedMarks {
        down_ends_at_ms: None,
        held_up_ends_at_ms: None,
        slowed: vec![SiteMark {
            origin: "https://a.example".into(),
            ends_at_ms: 1_764_417_602_000,
        }],
        refused: vec![],
        left_out: vec![],
    }
}

/// The store holding `isp-1` (checked, slowed on a site) and the local seed (never checked).
fn store() -> Arc<MemoryProxyStore> {
    let isp_url = format!("http://user:{SECRET}@isp.example:8080");
    let store = MemoryProxyStore::new(nr_shared::time::Clock::simulated(1_764_417_600_000))
        .with(checked(isp("isp-1", &isp_url)))
        .with(ProxyState::new(ProxySeed::local()))
        .marked("isp-1", slowed_on_a());
    Arc::new(store)
}

fn app_on(store: Arc<MemoryProxyStore>) -> Router {
    router().with_state(ProxyService::new(
        store,
        nr_shared::time::Clock::simulated(1_764_417_600_000),
    ))
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value, String) {
    let req = Request::builder().method(method).uri(uri);
    let req = match body {
        Some(b) => req
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, json, text)
}

fn seed(id: &str, kind: &str, url: Option<&str>) -> Value {
    json!({"id": id, "kind": kind, "url": url, "market": null, "sticky_ms": null})
}

fn marks_json() -> Value {
    json!({
        "down_until_ms": null,
        "held_up_until_ms": null,
        "slowed": [{"site": "https://a.example", "until_ms": 1_764_417_602_000u64}],
        "refused": [],
        "left_out": []
    })
}

#[tokio::test]
async fn list_and_read_mask_credentials() {
    let app = app_on(store());
    let (status, body, text) = call(&app, "GET", "/v1/proxies", None).await;
    assert_eq!(status, StatusCode::OK);
    let seeds = &body["items"];
    assert_eq!(body["next"], Value::Null);
    assert_eq!(seeds[0]["url"], "http://***@isp.example:8080");
    assert_eq!(seeds[0]["healthy"], true);
    assert_eq!(seeds[0]["last_check_ms"], 1_764_417_600_000u64);
    assert_eq!(
        (seeds[1]["id"].as_str(), seeds[1]["kind"].as_str()),
        (Some("local"), Some("local"))
    );
    assert_eq!(seeds[1]["url"], Value::Null);
    assert!(!text.contains(SECRET));

    let (status, body, text) = call(&app, "GET", "/v1/proxies/isp-1", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["url"], "http://***@isp.example:8080");
    assert!(!text.contains(SECRET));
}

#[tokio::test]
async fn the_seeds_are_listed_a_page_at_a_time_by_id() {
    let app = app_on(store());
    let (status, body, _) = call(&app, "GET", "/v1/proxies?limit=1", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    assert_eq!(body["items"][0]["id"], "isp-1");
    assert_eq!(body["next"], "isp-1");
    let (_, body, _) = call(&app, "GET", "/v1/proxies?limit=1&after=isp-1", None).await;
    assert_eq!(body["items"][0]["id"], "local");
    assert_eq!(body["next"], Value::Null);
    let (_, body, _) = call(&app, "GET", "/v1/proxies?after=local", None).await;
    assert_eq!(body["items"], json!([]));
    let (status, body, _) = call(&app, "GET", "/v1/proxies?limit=0", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_limit");
}

#[tokio::test]
async fn list_and_read_show_each_seeds_group_and_marks() {
    let app = app_on(store());
    let (_, body, _) = call(&app, "GET", "/v1/proxies", None).await;
    let seeds = &body["items"];
    assert_eq!(seeds[0]["group"], "prov-us");
    assert_eq!(seeds[0]["marks"], marks_json());
    assert_eq!(seeds[1]["group"], Value::Null);
    assert_eq!(
        seeds[1]["marks"],
        json!({"down_until_ms": null, "held_up_until_ms": null, "slowed": [], "refused": [], "left_out": []})
    );
    let (_, body, _) = call(&app, "GET", "/v1/proxies/isp-1", None).await;
    assert_eq!(body["marks"], marks_json());
}

#[tokio::test]
async fn a_created_seed_is_stored_unchecked_and_answered_masked() {
    let store = store();
    let app = app_on(store.clone());
    let url = format!("http://u-session-{{session}}:{SECRET}@gw.example:7000");
    let mut body = seed("res-us", "rotating", Some(&url));
    body["group"] = json!("prov-us");
    body["sticky_ms"] = json!(600_000);
    let (status, body, text) = call(&app, "POST", "/v1/proxies", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        body,
        json!({
            "id": "res-us", "kind": "rotating", "url": "http://***@gw.example:7000",
            "sticky_ms": 600_000, "group": "prov-us",
            "healthy": false, "ok_checks": 0, "fail_checks": 0
        })
    );
    assert!(!text.contains(SECRET));
    // Stored with its credentials, for a worker to check.
    let stored = store.stored("res-us").unwrap();
    assert_eq!(stored.seed.url.as_deref(), Some(url.as_str()));
    assert_eq!(stored.checked_at_ms, None);
}

#[tokio::test]
async fn a_seed_redefined_to_another_exit_is_checked_anew() {
    let store = store();
    let app = app_on(store.clone());
    let other = "http://u:p@other.example:8080";
    let (status, body, _) = call(
        &app,
        "POST",
        "/v1/proxies",
        Some(seed("isp-1", "isp", Some(other))),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["ok_checks"], 1, "its counters stay");
    assert_eq!(
        body["last_check_ms"],
        Value::Null,
        "another exit is not checked yet"
    );
    assert_eq!(
        store.stored("isp-1").unwrap().seed.url.as_deref(),
        Some(other)
    );
}

#[tokio::test]
async fn invalid_seeds_are_not_stored() {
    let store = store();
    let app = app_on(store.clone());
    let refused = |body: Value, code: &'static str, message: Option<&'static str>| {
        let app = app.clone();
        async move {
            let (status, body, _) = call(&app, "POST", "/v1/proxies", Some(body)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(body["error"]["code"], code);
            if let Some(message) = message {
                assert_eq!(body["error"]["message"], message);
            }
        }
    };
    // Rotating without {session}.
    refused(
        seed("r", "rotating", Some("http://gw:1")),
        "invalid_proxy",
        None,
    )
    .await;
    let unsticky = seed("r", "rotating", Some("http://u-{session}:p@gw:1"));
    refused(unsticky, "invalid_proxy", Some("a rotating seed needs sticky_ms, a second (1000) or more: how long a session keeps its exit")).await;
    refused(
        seed("l", "local", Some("http://x:1")),
        "invalid_proxy",
        Some("a local seed has no url"),
    )
    .await;
    let bad = format!("http://u:{SECRET}@bad example:1");
    refused(
        seed("i", "isp", Some(&bad)),
        "invalid_proxy",
        Some("url is not a valid proxy url"),
    )
    .await;
    let mut grouped = seed("isp-2", "isp", Some("http://u:p@isp2.example:1"));
    grouped["group"] = json!("a b");
    refused(grouped, "invalid_proxy", None).await;
    refused(seed("..", "local", None), "invalid_proxy", None).await;
    // Unknown kind: body rejection in the API error shape.
    refused(seed("x", "vpn", None), "invalid_body", None).await;
    // A field a seed does not name: refused as every request body's.
    let mut unknown = seed("isp-3", "isp", Some("http://u:p@isp3.example:1"));
    unknown["sticky_secs"] = json!(600);
    refused(unknown, "invalid_body", None).await;
    for id in ["r", "l", "i", "isp-2", "..", "x", "isp-3"] {
        assert_eq!(store.stored(id), None, "{id}");
    }
    // Ids in a path that are not valid.
    for uri in ["/v1/proxies/..", "/v1/proxies/a%2F..%2F..%2Fblobs"] {
        let (status, body, _) = call(&app, "GET", uri, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        assert_eq!(body["error"]["code"], "invalid_proxy_id");
    }
}

#[tokio::test]
async fn a_seed_not_stored_is_not_found_and_a_delete_removes_one() {
    let store = store();
    let app = app_on(store.clone());
    let (status, body, _) = call(&app, "GET", "/v1/proxies/nope", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body,
        json!({"error": {"code": "not_found", "message": "no such proxy seed"}})
    );
    let (status, _, text) = call(&app, "DELETE", "/v1/proxies/isp-1", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(text.is_empty());
    assert_eq!(store.stored("isp-1"), None);
    let (status, body, _) = call(&app, "DELETE", "/v1/proxies/isp-1", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
}

#[tokio::test]
async fn a_store_that_fails_is_a_dependency_error() {
    let store = store();
    store.down.store(true, Ordering::SeqCst);
    let app = app_on(store);
    let (status, body, _) = call(&app, "GET", "/v1/proxies", None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "dependency_unavailable");
    assert_eq!(
        body["error"]["message"],
        "valkey is unavailable, retry later"
    );
}
