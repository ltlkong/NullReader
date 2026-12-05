//! HTTP status of a finished task's answer (one not finished when the
//! answer is given is `202`), from its result:
//!
//! | result  | status |
//! |---------|--------|
//! | success | 200    |
//! | failed at its deadline, or with no route it had time for ([`TaskEnd::Deadline`], [`TaskEnd::OutOfTime`]) | 504 |
//! | failed otherwise | its cause's reason's row of the one table ([`nr_shared::tasks::ends::Row::status`]) |
//!
//! The reason is the failure's as the step that failed recorded it;
//! nothing here guesses from upstream HTTP status codes.

use axum::http::StatusCode;
use nr_shared::model::{TaskEnd, TaskResult};
use nr_shared::tasks::ends;

pub(crate) fn for_result(result: &TaskResult) -> StatusCode {
    match result {
        TaskResult::Success { .. } => StatusCode::OK,
        TaskResult::Failed {
            ended: TaskEnd::Deadline | TaskEnd::OutOfTime,
            ..
        } => StatusCode::GATEWAY_TIMEOUT,
        TaskResult::Failed { cause, .. } => StatusCode::from_u16(ends::of(cause).status)
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/helpers/status.rs"]
mod tests;
