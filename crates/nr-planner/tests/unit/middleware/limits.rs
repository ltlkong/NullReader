use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::post;
use tower::ServiceExt;

use super::*;

#[tokio::test]
async fn rejects_large_bodies_with_api_error() {
    use nr_shared::http::ApiJson;
    async fn echo(ApiJson(v): ApiJson<serde_json::Value>) -> String {
        v.to_string()
    }
    let app = with_body_limit(Router::new().route("/", post(echo)), 16);
    let req = |body: &'static str| {
        Request::post("/")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap()
    };
    assert_eq!(
        app.clone().oneshot(req("{}")).await.unwrap().status(),
        StatusCode::OK
    );
    let resp = app
        .oneshot(req(r#"{"k":"0123456789abcdef"}"#))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let body = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
    assert!(
        std::str::from_utf8(&body)
            .unwrap()
            .contains("body_too_large")
    );
}
