use axum::body::Body;
use axum::http::Request;
use nr_shared::model::{Failure, FailureReason, ScraperKind, TaskEnd};
use tower::ServiceExt;
use uuid::Uuid;

use super::*;

fn failed(reason: FailureReason, ended: TaskEnd) -> TaskResult {
    TaskResult::Failed {
        task_id: Uuid::from_u128(1),
        total_ms: 0,
        cause: Failure::new(reason, "x"),
        ended,
        results: Vec::new(),
    }
}

#[test]
fn a_success_is_200() {
    let result = TaskResult::Success {
        task_id: Uuid::from_u128(2),
        total_ms: 0,
        artifacts: Vec::new(),
        scraper: None,
        pages: Vec::new(),
        not_made: Vec::new(),
        results: Vec::new(),
        served_from: None,
    };
    assert_eq!(status_of(&result), StatusCode::OK);
}

#[test]
fn a_task_out_of_time_is_504_whatever_its_last_routes_failure() {
    for ended in [TaskEnd::Deadline, TaskEnd::OutOfTime] {
        for reason in [FailureReason::Blocked, FailureReason::NoSuchPage] {
            assert_eq!(
                status_of(&failed(reason, ended.clone())),
                StatusCode::GATEWAY_TIMEOUT,
                "{ended:?} {reason:?}"
            );
        }
    }
    assert_eq!(
        status_of(&failed(FailureReason::Timeout, TaskEnd::Deadline)),
        StatusCode::GATEWAY_TIMEOUT
    );
}

/// The one rule: the cause's blame, and for ours the end: 503 when no route could be taken or the
/// end not written, 500 for any other.
#[test]
fn a_failed_tasks_status_is_its_causes_blame_and_its_end() {
    use FailureReason as R;
    let refused = TaskEnd::Refused {
        scraper: ScraperKind::from_static("heavy"),
    };
    // The request's (422), the site's (502), and our exits' and sessions' (503, whatever the end).
    let by_blame = [
        // A crawl's start address robots.txt disallows: the request's.
        (R::Disallowed, StatusCode::UNPROCESSABLE_ENTITY),
        // A 404 is the request's: not an upstream failure.
        (R::NoSuchPage, StatusCode::UNPROCESSABLE_ENTITY),
        (R::NoSuchHost, StatusCode::UNPROCESSABLE_ENTITY),
        (R::ActionMisfit, StatusCode::UNPROCESSABLE_ENTITY),
        (R::HttpStatus, StatusCode::BAD_GATEWAY),
        (R::Blocked, StatusCode::BAD_GATEWAY),
        (R::ExitRefused, StatusCode::SERVICE_UNAVAILABLE),
        (R::SessionExpired, StatusCode::SERVICE_UNAVAILABLE),
        (R::RateLimited, StatusCode::BAD_GATEWAY),
        (R::ExitDns, StatusCode::SERVICE_UNAVAILABLE),
        (R::Connect, StatusCode::SERVICE_UNAVAILABLE),
    ];
    for (reason, want) in by_blame {
        for ended in [
            TaskEnd::NoRoute,
            refused.clone(),
            TaskEnd::OwnAnswer,
            TaskEnd::Closed,
        ] {
            assert_eq!(
                status_of(&failed(reason, ended.clone())),
                want,
                "{reason:?} {ended:?}"
            );
        }
    }
    let ours = [
        R::Timeout,
        R::NotTaken,
        R::Canceled,
        R::Unavailable,
        R::Storage,
        R::TooLarge,
        R::UsageLimit,
        R::Parser,
        R::Engine,
        R::RenderFailed,
    ];
    for reason in ours {
        for ended in [TaskEnd::NoRoute, TaskEnd::Unplanned, TaskEnd::Unrecorded] {
            assert_eq!(
                status_of(&failed(reason, ended.clone())),
                StatusCode::SERVICE_UNAVAILABLE,
                "{reason:?} {ended:?}"
            );
        }
        for ended in [
            refused.clone(),
            TaskEnd::OwnAnswer,
            TaskEnd::Closed,
            TaskEnd::Parse,
            TaskEnd::Lost,
            TaskEnd::Traffic,
            TaskEnd::TooLarge,
        ] {
            assert_eq!(
                status_of(&failed(reason, ended.clone())),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{reason:?} {ended:?}"
            );
        }
    }
}

#[tokio::test]
async fn rejects_large_bodies_with_api_error() {
    use nr_shared::http::ApiJson;
    async fn echo(ApiJson(v): ApiJson<serde_json::Value>) -> String {
        v.to_string()
    }
    let app = Router::new()
        .route("/", post(echo))
        .layer(DefaultBodyLimit::max(16));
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
