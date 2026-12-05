//! `GET /healthz`: liveness only, every HTTP service's own (the gateway, the planner, the worker).

use axum::Router;
use axum::routing::get;

use crate::api::paths;

/// Liveness probe: `ok` while the process is running.
#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = paths::HEALTH,
    tag = "Health",
    summary = "Liveness check",
    description = "Answers `ok` while the gateway process is running. It does not check the planner or the worker.",
    responses((status = 200, description = "The gateway is alive.", body = String, content_type = "text/plain", example = "ok"))
))]
pub async fn healthz() -> &'static str {
    "ok"
}

/// The liveness route, to merge into a service's router.
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new().route(paths::HEALTH, get(healthz))
}

#[cfg(test)]
#[path = "../../tests/unit/http/health.rs"]
mod tests;
