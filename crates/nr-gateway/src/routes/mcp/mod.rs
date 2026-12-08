//! MCP at the gateway. Tools use the same planner and worker APIs as HTTP clients.

mod results;
mod tools;

use std::sync::Arc;

use axum::Router;
use nr_shared::api::BODY_LIMIT_BYTES;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use tokio_util::sync::CancellationToken;

use crate::app::AppState;

pub(super) fn router(
    state: AppState,
    extra_hosts: Vec<String>,
    shutdown: CancellationToken,
) -> Router {
    let mut config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_max_request_body_bytes(BODY_LIMIT_BYTES)
        .with_cancellation_token(shutdown)
        .enforce_origin_validation();
    config.allowed_hosts.extend(extra_hosts);
    let server = tools::NullReader::new(state);
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    Router::new().route_service("/mcp", service)
}

#[cfg(test)]
#[path = "../../../tests/unit/routes/mcp/mod.rs"]
mod tests;
