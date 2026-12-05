use axum::extract::{FromRequest, FromRequestParts};
use axum::http::StatusCode;
use axum::response::IntoResponse;

use crate::api::{PageQuery, ScrapeRequest};
use crate::http::{ApiError, ApiJson, ApiQuery};

async fn body_of(err: ApiError) -> serde_json::Value {
    let resp = err.into_response();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn renders_consistent_shape() {
    let err = ApiError::bad_request("invalid_url", "nope");
    assert_eq!(
        err.clone().into_response().status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        body_of(err).await,
        serde_json::json!({"error": {"code": "invalid_url", "message": "nope"}})
    );
    let err = ApiError::not_found("nope");
    assert_eq!(err.clone().into_response().status(), StatusCode::NOT_FOUND);
    assert_eq!(
        body_of(err).await,
        serde_json::json!({"error": {"code": "not_found", "message": "nope"}})
    );
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn an_error_about_a_task_names_it() {
    let id = uuid::Uuid::from_u128(7);
    let err = ApiError::from(crate::records::Error::from(sqlx::Error::PoolTimedOut)).for_task(id);
    assert_eq!(
        err.clone().into_response().status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    let v = body_of(err).await;
    assert_eq!(v["error"]["code"], "dependency_unavailable");
    assert_eq!(v["error"]["task_id"], id.to_string());
}

/// A route's own failure (a store that failed) is answered 500 and logged as an error, with its
/// causes.
#[test]
fn a_routes_own_failure_is_internal_and_logged() {
    let errors = nr_testing::logs::errors();
    let cause = std::io::Error::other("refused");
    let err = ApiError::failed(&cause);
    assert_eq!(
        (err.status, err.code),
        (StatusCode::INTERNAL_SERVER_ERROR, "internal")
    );
    assert!(
        errors.said(&["request failed", "refused"]),
        "{:?}",
        errors.lines()
    );
}

async fn rejected_as(content_type: &str, body: &'static str) -> ApiError {
    let req = axum::http::Request::builder()
        .method("POST")
        .header("content-type", content_type)
        .body(axum::body::Body::from(body))
        .unwrap();
    match ApiJson::<ScrapeRequest>::from_request(req, &()).await {
        Err(err) => err,
        Ok(_) => panic!("accepted {body}"),
    }
}

#[tokio::test]
async fn a_body_that_does_not_fit_the_schema_is_a_bad_request() {
    let rejected = |body| rejected_as("application/json", body);
    // A field the schema does not have, one of the wrong type, one missing: each is 400.
    for body in [
        r#"{"url": "https://a.example/", "format": ["doc-a"]}"#,
        r#"{"url": 5}"#,
        r#"{"sync": true}"#,
    ] {
        let err = rejected(body).await;
        assert_eq!(
            (err.status, err.code),
            (StatusCode::BAD_REQUEST, "invalid_body"),
            "{body}"
        );
    }
    // Not JSON at all: 400 too; not declared JSON: 415.
    let err = rejected(r#"{"url": "#).await;
    assert_eq!(
        (err.status, err.code),
        (StatusCode::BAD_REQUEST, "invalid_body")
    );
    let err = rejected_as("text/plain", "{}").await;
    assert_eq!(
        (err.status, err.code),
        (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_media_type")
    );
}

#[tokio::test]
async fn a_query_that_does_not_fit_its_parameters_is_a_bad_request() {
    async fn read(uri: &str) -> Result<PageQuery, ApiError> {
        let (mut parts, ()) = axum::http::Request::builder()
            .uri(uri)
            .body(())
            .unwrap()
            .into_parts();
        ApiQuery::<PageQuery>::from_request_parts(&mut parts, &())
            .await
            .map(|q| q.0)
    }
    // A parameter of the wrong type, one the query does not have: each is 400.
    for uri in ["/v1/tasks?limit=ten", "/v1/tasks?status=todo"] {
        let err = read(uri).await.unwrap_err();
        assert_eq!(
            (err.status, err.code),
            (StatusCode::BAD_REQUEST, "invalid_query"),
            "{uri}"
        );
    }
    let asked = read("/v1/tasks?limit=5&after=x").await.unwrap();
    assert_eq!((asked.limit, asked.after.as_deref()), (Some(5), Some("x")));
}
