//! The largest body of a request: requests are small JSON documents.

use axum::Router;
use axum::extract::DefaultBodyLimit;

/// Request bodies are small JSON documents; anything larger is rejected by the extractors with 413.
pub(crate) fn with_body_limit<S>(router: Router<S>, bytes: usize) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    router.layer(DefaultBodyLimit::max(bytes))
}

#[cfg(test)]
#[path = "../../tests/unit/middleware/limits.rs"]
mod tests;
