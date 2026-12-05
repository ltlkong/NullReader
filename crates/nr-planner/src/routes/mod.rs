//! The planner's HTTP API: the requests the gateway forwards to it, on the public API's paths and
//! in its shapes, and its own liveness (`GET /healthz`).

mod capabilities;
mod crawl;
mod map;
mod scrape;
mod search;

use std::time::Instant;

use axum::http::StatusCode;
use axum::http::header::LOCATION;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use nr_shared::api::{BODY_LIMIT_BYTES, TaskView, paths};
use nr_shared::model::TaskStatus;
use nr_shared::records::state::State;

use crate::app::AppState;
use crate::helpers::status;
use crate::helpers::validation::ValidRequest;
use crate::middleware;
use nr_shared::http::{ApiError, health};

pub(crate) fn router(state: AppState) -> Router {
    let v1 = Router::new()
        .route(paths::SCRAPE, post(scrape::create))
        .route(paths::CRAWL, post(crawl::create))
        .route(paths::MAP, post(map::create))
        .route(paths::SEARCH, post(search::create))
        .route(paths::CAPABILITIES, get(capabilities::get))
        .with_state(state);
    let v1 = middleware::with_body_limit(v1, BODY_LIMIT_BYTES);
    let app = health::router()
        .merge(v1)
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed);
    nr_shared::http::with_observability(app)
}

/// Creates the task of `req`, a request taken at `started`.
async fn answer(
    state: &AppState,
    req: ValidRequest,
    started: Instant,
) -> Result<Response, ApiError> {
    let created = state.requests.create(req).await?;
    let Some(waiter) = created.waiter else {
        return Ok(accepted(TaskView::pending(created.id, TaskStatus::Todo)));
    };
    match state.requests.wait(waiter, created.deadline_at_ms).await? {
        State::Finished(result) => {
            let code = status::for_result(&result);
            let mut view = TaskView::finished(*result);
            view.elapsed_ms = Some(started.elapsed().as_millis() as u64);
            Ok((code, Json(view)).into_response())
        }
        State::Open(current) => Ok(accepted(TaskView::pending(created.id, current))),
    }
}

/// 202 with a pointer to where the task can be polled.
fn accepted(view: TaskView) -> Response {
    let location = paths::task(view.task_id);
    (StatusCode::ACCEPTED, [(LOCATION, location)], Json(view)).into_response()
}

async fn not_found() -> ApiError {
    ApiError::not_found("no such route")
}

async fn method_not_allowed() -> ApiError {
    ApiError::new(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "method not allowed on this route",
    )
}
