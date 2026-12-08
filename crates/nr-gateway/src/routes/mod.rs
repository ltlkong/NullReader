//! The public HTTP API: its routing table, each path forwarded to the service whose work it is, and
//! its documents.

mod batch;
mod blobs;
mod capabilities;
mod crawl;
mod docs;
mod load_shed;
mod map;
mod mcp;
mod parse;
mod proxies;
mod scrape;
mod search;
mod seeds;
mod tasks;

use axum::Router;
use axum::http::StatusCode;
use tokio_util::sync::CancellationToken;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use nr_shared::http::{ApiError, health};

pub(crate) fn router(
    state: AppState,
    in_flight: usize,
    uploads_in_flight: usize,
    mcp_allowed_hosts: Vec<String>,
    shutdown: CancellationToken,
) -> Router {
    let (v1, mut v1_doc) = v1_api().split_for_parts();
    let (upload, upload_doc) = upload_api().split_for_parts();
    v1_doc.merge(upload_doc);
    let mcp = mcp::router(state.clone(), mcp_allowed_hosts, shutdown);
    let api = load_shed::with_load_shed(v1.with_state(state.clone()).merge(mcp), in_flight);
    // A file uploaded to be parsed is counted apart, by its own limit.
    let upload = load_shed::with_load_shed(upload.with_state(state), uploads_in_flight);
    let (health, health_doc) = health_api().split_for_parts();

    // Health and the documentation stay outside the in-flight limit.
    let app = health
        .merge(docs::router(docs::document(v1_doc, health_doc)))
        .merge(api)
        .merge(upload)
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed);
    nr_shared::http::with_observability(app)
}

/// The routing table: every `/v1` route, each forwarded to its service.
fn v1_api() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        // The planner's: a task made (a scrape, a batch scrape, a crawl, a map, a search), and what
        // can be asked of it.
        .routes(routes!(scrape::create))
        .routes(routes!(batch::create))
        .routes(routes!(crawl::create))
        .routes(routes!(map::create))
        .routes(routes!(search::create))
        .routes(routes!(capabilities::get))
        // The worker's: the tasks listed, a task read, its files, the seed sets, the proxy seeds.
        .routes(routes!(tasks::list))
        .routes(routes!(tasks::get))
        .routes(routes!(tasks::detail))
        .routes(routes!(blobs::download))
        .routes(routes!(seeds::list))
        .routes(routes!(seeds::replace))
        .routes(routes!(proxies::list, proxies::create))
        .routes(routes!(proxies::read, proxies::delete))
}

/// The planner's `POST /v1/parse`, its in-flight count its own.
fn upload_api() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(parse::create))
}

fn health_api() -> OpenApiRouter {
    OpenApiRouter::new().routes(routes!(health::healthz))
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
