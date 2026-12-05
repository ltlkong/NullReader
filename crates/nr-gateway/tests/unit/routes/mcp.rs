use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Json;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::routing::{get, post};
use nr_shared::api::paths;
use serde_json::{Value, json};
use tower::ServiceExt as _;

use super::*;
use crate::services::forward::{Upstream, client};

const ID: &str = "0193a0b4-7c2e-7d1a-9f00-000000000001";
const KEY: &str = "a/test/markdown.md";
const LIMIT: usize = 24 * 1024;

async fn upstream(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

fn request() -> axum::http::request::Builder {
    Request::post("/mcp")
        .header(header::HOST, "localhost:8088")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-11-25")
}

async fn rpc(app: &Router, method: &str, params: Value) -> Value {
    let response = app
        .clone()
        .oneshot(
            request()
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0", "id": 1, "method": method, "params": params
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 512 * 1024).await.unwrap();
    let reply: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(reply["result"].is_object(), "{reply}");
    reply["result"].clone()
}

async fn call(app: &Router, name: &str, arguments: Value) -> Value {
    rpc(
        app,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    )
    .await
}

#[tokio::test]
async fn agent_gets_markdown_directly_or_by_resuming_an_accepted_task() {
    let posted = Arc::new(AtomicUsize::new(0));
    let planner = upstream(Router::new().route(
        paths::SCRAPE,
        post({
            let posted = Arc::clone(&posted);
            move |Json(body): Json<Value>| {
                let posted = Arc::clone(&posted);
                async move {
                    assert_eq!(
                        body,
                        json!({
                            "url": "https://example.com/", "formats": ["markdown"], "sync": false
                        })
                    );
                    posted.fetch_add(1, Ordering::Relaxed);
                    (
                        StatusCode::ACCEPTED,
                        Json(json!({"task_id": ID, "status": "todo", "artifacts": []})),
                    )
                }
            }
        }),
    ))
    .await;
    let markdown = format!("# {}例\n", "x".repeat(LIMIT - 3));
    let worker = upstream(
        Router::new()
            .route(
                &paths::task(ID),
                get(|| async {
                    Json(json!({"task_id": ID, "status": "success", "artifacts": [{
                        "format": "markdown", "storage_key": KEY, "size": LIMIT + 3,
                        "content_type": "text/markdown; charset=utf-8"
                    }]}))
                }),
            )
            .route(
                &paths::blob(KEY),
                get({
                    let markdown = markdown.clone();
                    move || async move { ([(header::CONTENT_TYPE, "text/markdown")], markdown) }
                }),
            ),
    )
    .await;
    let http = client().unwrap();
    let state = AppState {
        planner: Upstream::new("planner", &planner, http.clone(), Duration::from_secs(2)),
        worker: Upstream::new("worker", &worker, http, Duration::from_secs(2)),
    };
    let app = router(state, Vec::new(), CancellationToken::new());
    let list = rpc(&app, "tools/list", json!({})).await;
    let names: Vec<_> = list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 7);
    assert!(names.contains(&"scrape"));

    let direct = call(&app, "scrape", json!({"url": "https://example.com/"})).await;
    assert_eq!(direct["structuredContent"]["task"]["status"], "success");
    assert_eq!(
        direct["structuredContent"]["artifact"]["next_offset"],
        LIMIT - 1
    );
    let tail = call(
        &app,
        "read_artifact",
        json!({"storage_key": KEY, "offset": LIMIT - 1}),
    )
    .await;
    assert_eq!(tail["content"][0]["text"], "例\n");
    assert!(tail["structuredContent"]["artifact"]["next_offset"].is_null());
    assert_eq!(
        direct["content"][0]["text"].as_str().unwrap().to_owned() + "例\n",
        markdown
    );

    let queued = call(
        &app,
        "scrape",
        json!({"url": "https://example.com/", "wait_ms": 0}),
    )
    .await;
    assert_eq!(queued["structuredContent"]["task"]["status"], "todo");
    let resumed = call(&app, "get_task", json!({"task_id": ID})).await;
    assert_eq!(direct, resumed);
    assert_eq!(posted.load(Ordering::Relaxed), 2);

    let wrong_origin = request()
        .header(header::ORIGIN, "https://example.com")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.oneshot(wrong_origin).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
}
