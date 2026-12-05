//! The query of every list, checked: the one reading of `limit`.

use axum::http::StatusCode;

use super::ApiError;
use crate::api::{PAGE_LIMIT_MOST, PageQuery};

/// How many items the page asked for holds.
///
/// # Errors
/// 400 `invalid_limit` when `limit` is outside 1 to [`PAGE_LIMIT_MOST`].
pub fn page_size(query: &PageQuery) -> Result<u32, ApiError> {
    query.size().ok_or_else(|| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_limit",
            format!(
                "limit is {}, not of 1 to {PAGE_LIMIT_MOST}",
                query.limit.unwrap_or_default()
            ),
        )
    })
}

/// The 400 `invalid_after` for a cursor that is no `next` of the list's pages.
pub fn invalid_after(after: &str, what: &str) -> ApiError {
    ApiError::bad_request(
        "invalid_after",
        format!("after {after:?} is no `next` a page of {what} gave"),
    )
}

#[cfg(test)]
#[path = "../../tests/unit/http/page.rs"]
mod tests;
