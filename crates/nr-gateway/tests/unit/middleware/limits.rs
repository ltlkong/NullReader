use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use tower::ServiceExt;

use super::*;

async fn slow() -> &'static str {
    tokio::time::sleep(Duration::from_millis(200)).await;
    "done"
}

/// Simulated clock: the handler's 200 ms "work" and the 50 ms head start are virtual and take no
/// real time.
#[tokio::test(start_paused = true)]
async fn sheds_beyond_limit_across_routes() {
    let app = with_load_shed(
        Router::new().route("/a", get(slow)).route("/b", get(slow)),
        1,
    );
    let first = tokio::spawn(
        app.clone()
            .oneshot(Request::get("/a").body(Body::empty()).unwrap()),
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    // A different route shares the same limit.
    let second = app
        .clone()
        .oneshot(Request::get("/b").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(second.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = axum::body::to_bytes(second.into_body(), 1024)
        .await
        .unwrap();
    assert!(std::str::from_utf8(&body).unwrap().contains("overloaded"));
    assert_eq!(first.await.unwrap().unwrap().status(), StatusCode::OK);
    // The slot is free again.
    let third = app
        .oneshot(Request::get("/a").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(third.status(), StatusCode::OK);
}
