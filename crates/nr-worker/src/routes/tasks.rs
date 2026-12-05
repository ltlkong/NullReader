//! `GET /v1/tasks`, `GET /v1/tasks/{id}` and `GET /v1/tasks/{id}/detail`.

use axum::Json;
use axum::extract::{Path, State};
use nr_shared::api::{Page, PageQuery, TaskDetail, TaskSummary, TaskView};
use nr_shared::model::TaskId;
use nr_shared::records::state::State as TaskState;

use crate::services::tasks::{TaskService, view};
use nr_shared::http::{ApiError, ApiQuery, invalid_after, page_size};

/// The tasks a page at a time, newest first, by what their rows hold.
pub(super) async fn list(
    State(tasks): State<TaskService>,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<Page<TaskSummary>>, ApiError> {
    let (after, size) = page_asked(&query)?;
    Ok(Json(tasks.list(after, size).await?))
}

/// Status, and for finished tasks the artifacts (storage keys) or the failure.
pub(super) async fn get(
    State(tasks): State<TaskService>,
    Path(id): Path<String>,
) -> Result<Json<TaskView>, ApiError> {
    let id = parse_id(&id)?;
    match tasks.lookup(id).await? {
        Some(state) => Ok(Json(view(id, state))),
        None => Err(ApiError::not_found("no such task")),
    }
}

/// What happened in a task, step by step.
pub(super) async fn detail(
    State(tasks): State<TaskService>,
    Path(id): Path<String>,
) -> Result<Json<TaskDetail>, ApiError> {
    let id = parse_id(&id)?;
    match tasks.detail(id).await? {
        Some(record) => Ok(Json(view::detail(record))),
        None => Err(ApiError::not_found("no such task")),
    }
}

fn view(id: TaskId, state: TaskState) -> TaskView {
    match state {
        TaskState::Finished(result) => TaskView::finished(*result),
        TaskState::Open(status) => TaskView::pending(id, status),
    }
}

/// The task a page of the tasks begins after and how many it holds.
fn page_asked(query: &PageQuery) -> Result<(Option<TaskId>, u32), ApiError> {
    let size = page_size(query)?;
    let after = match query.after.as_deref() {
        None => None,
        Some(after) => Some(
            after
                .parse()
                .map_err(|_| invalid_after(after, "the tasks"))?,
        ),
    };
    Ok((after, size))
}

fn parse_id(raw: &str) -> Result<TaskId, ApiError> {
    raw.parse()
        .map_err(|_| ApiError::bad_request("invalid_task_id", "task id must be a UUID"))
}

#[cfg(test)]
#[path = "../../tests/unit/routes/tasks.rs"]
mod tests;
