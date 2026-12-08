//! The planner's HTTP API: the requests the gateway forwards to it, on the public API's paths and
//! in its shapes, and its own liveness (`GET /healthz`).

mod capabilities;
mod parents;
mod parse;
mod scrape;

use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::http::header::LOCATION;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use nr_shared::api::{BODY_LIMIT_BYTES, TaskView, UPLOAD_LIMIT_BYTES, paths};
use nr_shared::model::{TaskResult, TaskStatus};
use nr_shared::records::state::State;
use nr_shared::tasks::ends;

use crate::app::AppState;
use crate::helpers::validation::ValidRequest;
use crate::services::requests::Created;
use nr_shared::http::{ApiError, health};

pub(crate) fn router(state: AppState) -> Router {
    let v1 = Router::new()
        .route(paths::SCRAPE, post(scrape::create))
        .route(paths::CRAWL, post(parents::crawl))
        .route(paths::MAP, post(parents::map))
        .route(paths::SEARCH, post(parents::search))
        .route(paths::BATCH_SCRAPE, post(parents::batch))
        .route(paths::CAPABILITIES, get(capabilities::get))
        .with_state(state.clone())
        // Request bodies are small JSON documents; anything larger is refused by the extractors with
        // 413.
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES));
    // An uploaded file's form has a limit of its own.
    let upload = Router::new()
        .route(paths::PARSE, post(parse::create))
        .with_state(state)
        .layer(DefaultBodyLimit::max(UPLOAD_LIMIT_BYTES));
    let app = health::router()
        .merge(v1)
        .merge(upload)
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed);
    nr_shared::http::with_observability(app)
}

/// Creates the task of `req`.
async fn answer(state: &AppState, req: ValidRequest) -> Result<Response, ApiError> {
    let created = state.requests.create(req).await?;
    respond(state, created).await
}

/// Answers the task `created`: 202 for an async request, else once it finished or its wait ended.
async fn respond(state: &AppState, created: Created) -> Result<Response, ApiError> {
    let Some(waiter) = created.waiter else {
        return Ok(accepted(TaskView::pending(created.id, TaskStatus::Todo)));
    };
    match state.requests.wait(waiter, created.deadline_at_ms).await? {
        State::Finished(result) => {
            let code = status_of(&result);
            Ok((code, Json(TaskView::finished(*result))).into_response())
        }
        State::Open(current) => Ok(accepted(TaskView::pending(created.id, current))),
    }
}

/// HTTP status of a finished task's answer (one not finished when the answer is given is `202`),
/// from its result: `200` for a success, and for a failure the one rule's, from its end and its
/// cause's blame ([`ends::status`], [`nr_shared::model::TaskEnd::status`]).
///
/// The reason is the failure's as the step that failed recorded it; nothing here guesses from
/// upstream HTTP status codes.
fn status_of(result: &TaskResult) -> StatusCode {
    match result {
        TaskResult::Success { .. } => StatusCode::OK,
        TaskResult::Failed { ended, cause, .. } => StatusCode::from_u16(ends::status(ended, cause))
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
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

#[cfg(test)]
#[path = "../../tests/unit/routes/mod.rs"]
mod tests;
