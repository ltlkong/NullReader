use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};
use serde_json::{Value, json};

use super::*;
use crate::model::Format;

const TASK: &str = "0193f1b2-aaaa-7bbb-8ccc-0123456789ab";

async fn serve(app: Router) -> GatewayClient {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    GatewayClient::new(&format!("http://{addr}/"), "test").unwrap()
}

fn body(url: &str) -> ScrapeRequest {
    ScrapeRequest::new(url, vec![Format::from_static("fmt-a")])
}

#[test]
fn error_bodies() {
    match api_error(400, r#"{"error":{"code":"invalid_url","message":"bad"}}"#) {
        ClientError::Api {
            status,
            code,
            message,
        } => assert_eq!(
            (status, code.as_str(), message.as_str()),
            (400, "invalid_url", "bad")
        ),
        other => panic!("{other:?}"),
    }
    match api_error(502, "<html>Bad Gateway</html>") {
        ClientError::Api { code, message, .. } => {
            assert_eq!(code, "http_502");
            assert!(message.contains("Bad Gateway"));
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_failed_task_is_a_reply_and_a_refusal_an_error() {
    let scrape = |axum::Json(b): axum::Json<Value>| async move {
        if b["url"] == "https://example.com/" {
            let task = json!({"task_id": TASK, "status": "failed", "artifacts": [],
                "error": {"code": "blocked", "reason": "blocked", "blame": "site", "message": "m"}});
            (StatusCode::BAD_GATEWAY, axum::Json(task))
        } else {
            let err = json!({"error": {"code": "no_scrapers", "message": "none"}});
            (StatusCode::SERVICE_UNAVAILABLE, axum::Json(err))
        }
    };
    let client = serve(Router::new().route(paths::SCRAPE, post(scrape))).await;

    let reply = client
        .scrape(&body("https://example.com/"), None)
        .await
        .unwrap();
    assert_eq!(reply.body.status, crate::model::TaskStatus::Failed);
    assert!(reply.raw.contains("blocked"));
    match client.scrape(&body("https://example.org/"), None).await {
        Err(ClientError::Api { status, code, .. }) => {
            assert_eq!((status, code.as_str()), (503, "no_scrapers"));
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_list_is_asked_a_page_at_a_time_and_a_blob_by_its_key() {
    let list = |axum::extract::RawQuery(query): axum::extract::RawQuery| async move {
        axum::Json(json!({"items": [], "next": query}))
    };
    let app = Router::new()
        .route(paths::PROXIES, get(list))
        .route("/v1/blobs/a/t/fmt-a.md", get(|| async { "# Hi" }));
    let client = serve(app).await;

    let query = PageQuery {
        limit: Some(5),
        after: Some("isp-1".into()),
    };
    let page = client.proxies(&query).await.unwrap().body;
    assert_eq!(page.next.as_deref(), Some("limit=5&after=isp-1"));
    let first = client.proxies(&PageQuery::default()).await.unwrap().body;
    assert_eq!(first.next, None, "no query for the first page");

    let blob = client.blob("a/t/fmt-a.md").await.unwrap();
    assert_eq!(blob.text().await.unwrap(), "# Hi");
    assert!(matches!(
        client.blob("a/missing").await,
        Err(ClientError::Api { status: 404, .. })
    ));
}

#[tokio::test]
async fn a_key_or_an_id_that_would_alter_the_path_is_not_sent() {
    // No gateway listens: a call that were sent would fail as a transport's.
    let client = GatewayClient::new("http://127.0.0.1:9", "test").unwrap();
    for key in ["", "/a", "a/../b", "a?x", "a#b", "a b"] {
        assert!(
            matches!(
                client.blob(key).await,
                Err(ClientError::Argument {
                    what: "storage key",
                    ..
                })
            ),
            "{key:?}"
        );
    }
    let long = "a".repeat(129);
    for id in ["", ".", "..", "a/b", "a?b", "a b", long.as_str()] {
        assert!(
            matches!(
                client.proxy(id).await,
                Err(ClientError::Argument {
                    what: "proxy id",
                    ..
                })
            ),
            "{id:?}"
        );
        assert!(
            matches!(
                client.remove_proxy(id).await,
                Err(ClientError::Argument { .. })
            ),
            "{id:?}"
        );
    }
}
