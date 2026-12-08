//! The routes against an in-memory store holding a kind's sets as a worker stored them at its
//! start.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use nr_shared::seed::{SeedSets, SeedStore, SetDir, Swap};
use nr_testing::seed::MemorySeedStore;
use serde_json::{Value, json};
use tower::ServiceExt;

use nr_shared::api::SET_LIMIT_BYTES;

use super::router;
use crate::services::seeds::SeedService;

/// axum's default body limit, which an upload is not held to.
const OTHER_BODIES: usize = 2 * 1024 * 1024;

/// The kind's sets as a worker starts with them: `base`, holding `rules.yaml`, then `more`, empty.
async fn started() -> MemorySeedStore {
    let store = MemorySeedStore::new();
    let dir = |name: &str, files: &[(&str, &str)]| {
        let dir = std::env::temp_dir().join(format!(
            "nr-seed-route-{}",
            nr_shared::time::Clock::Wall.new_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        SetDir {
            name: name.into(),
            dir,
        }
    };
    let dirs = vec![dir("base", &[("rules.yaml", RULE)]), dir("more", &[])];
    SeedSets::new(store.clone(), "rules", dirs)
        .start()
        .await
        .unwrap();
    store
}

/// The routes as the worker serves them.
fn app_on(store: &MemorySeedStore) -> Router {
    router().with_state(SeedService::new(Arc::new(store.clone()), 1 << 20))
}

async fn put_set(app: &Router, kind: &str, name: &str, body: String) -> (StatusCode, Value) {
    let req = Request::put(format!("/v1/seeds/{kind}/{name}"))
        .header("content-type", "application/json")
        .body(Body::from(body))
        .unwrap();
    send(app, req).await
}

async fn get(app: &Router, kind: &str) -> (StatusCode, Value) {
    send(
        app,
        Request::get(format!("/v1/seeds/{kind}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn rules(text: &str) -> String {
    json!({"files": {"rules.yaml": text}}).to_string()
}

const RULE: &str = "- id: mine\n  means: refused\n  when: [status: 403]\n";

#[tokio::test]
async fn an_upload_is_applied_and_answered_with_the_new_version() {
    let store = started().await;
    let app = app_on(&store);
    // Larger than any other body may be, within the upload's own limit.
    let text = format!("{RULE}# {}\n", "x".repeat(OTHER_BODIES + 1));
    let (status, body) = put_set(&app, "rules", "more", rules(&text)).await;
    assert_eq!(status, StatusCode::OK);
    let version = store.stored("rules").version.unwrap();
    assert_eq!(
        body,
        json!({"kind": "rules", "set": "more", "version": version})
    );
}

/// The worker checks nothing of a set: what its kind's services would refuse is written as given.
#[tokio::test]
async fn an_upload_is_written_unchecked() {
    let store = started().await;
    let app = app_on(&store);
    let body = json!({"files": {"rules.yaml": "- id: [", "unknown.txt": "x"}}).to_string();
    let (status, _) = put_set(&app, "rules", "more", body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        store.stored("rules").sets["more"],
        r#"{"rules.yaml":"- id: [","unknown.txt":"x"}"#
    );
}

#[tokio::test]
async fn an_upload_of_a_set_with_no_place_says_why_and_changes_nothing() {
    let store = started().await;
    let app = app_on(&store);
    let before = store.stored("rules");
    let (status, body) = put_set(&app, "rules", "other", rules(RULE)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
    assert_eq!(
        body["error"]["message"],
        "no rules seed set is named \"other\" here; the sets are, in their order: base, more"
    );

    // A kind with no sets stored.
    let (status, body) = put_set(&app, "nothing", "base", rules(RULE)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body["error"]["message"],
        "no nothing seed set is named \"base\" here; the sets are, in their order: none"
    );
    // A fetched kind is downloaded, never uploaded as a set.
    for kind in ["block-lists", "notice-lists"] {
        let (status, body) = put_set(&app, kind, "base", rules(RULE)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        assert_eq!(body["error"]["code"], "fetched_seed_kind", "{kind}");
    }
    assert_eq!(store.stored("rules"), before);
}

#[tokio::test]
async fn what_the_worker_refuses_changes_nothing() {
    let store = started().await;
    let app = app_on(&store);
    let before = store.stored("rules");
    for name in ["Base", "a.b", "..", &"x".repeat(65)] {
        let (status, body) = put_set(&app, "rules", name, rules(RULE)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(body["error"]["code"], "invalid_seed_set_name", "{name}");
    }
    // Not the schema: a field it does not have, a file that is no text.
    for body in [
        json!({"files": {}, "extra": 1}),
        json!({"files": {"rules.yaml": ["a"]}}),
        json!({"rules.yaml": "x"}),
    ] {
        let (status, body) = put_set(&app, "rules", "more", body.to_string()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "invalid_body");
    }
    // Larger than an upload may be: refused, and it says so.
    let (status, body) = put_set(&app, "rules", "more", rules(&"x".repeat(SET_LIMIT_BYTES))).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"]["code"], "body_too_large");
    assert_eq!(store.stored("rules"), before);
}

#[tokio::test]
async fn a_kind_is_listed_as_stored() {
    let store = MemorySeedStore::new();
    let app = app_on(&store);
    let (status, body) = get(&app, "rules").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
    let order = ["two".to_string(), "one".to_string()];
    let write = [
        ("one".to_string(), r#"{"a.yaml":"1"}"#.to_string()),
        ("two".to_string(), r#"{"b.yaml":"2"}"#.to_string()),
    ];
    let swap = Swap {
        read_at: None,
        order: Some(&order),
        write: &write,
        drop: &[],
        version: "v1",
    };
    assert!(store.swap("rules", &swap).await.unwrap());
    let (status, body) = get(&app, "rules").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"items": [
            {"name": "two", "files": {"b.yaml": "2"}},
            {"name": "one", "files": {"a.yaml": "1"}},
        ], "next": null})
    );
    // A page at a time, the cursor the name of the last set.
    let (_, body) = get(&app, "rules?limit=1").await;
    assert_eq!(
        body,
        json!({"items": [{"name": "two", "files": {"b.yaml": "2"}}], "next": "two"})
    );
    let (_, body) = get(&app, "rules?limit=1&after=two").await;
    assert_eq!(
        body,
        json!({"items": [{"name": "one", "files": {"a.yaml": "1"}}], "next": null})
    );
    let (status, body) = get(&app, "rules?after=three").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_after");
    let (status, body) = get(&app, "rules?limit=0").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_limit");
    // A fetched kind is downloaded, never listed as sets.
    let texts = [(
        "https://lists.example/a.txt".to_string(),
        "||a^".to_string(),
    )];
    let fetched = Swap {
        read_at: None,
        order: None,
        write: &texts,
        drop: &[],
        version: "f1",
    };
    assert!(store.swap("block-lists", &fetched).await.unwrap());
    let (status, body) = get(&app, "block-lists").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "fetched_seed_kind");
    let (status, body) = get(&app, "Rules").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_seed_set_name");
}
