//! `POST /v1/crawl`, `POST /v1/map`, `POST /v1/search` and `POST /v1/batch/scrape`: each parent's
//! request checked with what its children are asked for, then the parent created.

use axum::extract::State;
use axum::response::Response;
use nr_shared::api::{BatchScrapeRequest, CrawlRequest, MapRequest, SearchRequest};

use super::answer;
use crate::app::AppState;
use crate::services::requests::parents::{self, Parent};
use nr_shared::http::{ApiError, ApiJson};

pub(super) async fn crawl(
    State(state): State<AppState>,
    ApiJson(req): ApiJson<CrawlRequest>,
) -> Result<Response, ApiError> {
    create(&state, parents::crawl(req, &state.checking())?).await
}

pub(super) async fn map(
    State(state): State<AppState>,
    ApiJson(req): ApiJson<MapRequest>,
) -> Result<Response, ApiError> {
    create(&state, parents::map(req, &state.checking())?).await
}

/// Its children are its result pages.
pub(super) async fn search(
    State(state): State<AppState>,
    ApiJson(req): ApiJson<SearchRequest>,
) -> Result<Response, ApiError> {
    create(&state, parents::search(req, &state.checking())?).await
}

/// Every address of it is checked.
pub(super) async fn batch(
    State(state): State<AppState>,
    ApiJson(req): ApiJson<BatchScrapeRequest>,
) -> Result<Response, ApiError> {
    create(&state, parents::batch(req, &state.checking())?).await
}

/// Check that what the children of `parent`, a request checked, are asked for is served; create it.
async fn create(state: &AppState, parent: Parent) -> Result<Response, ApiError> {
    parent.served(&state.directory.snapshot(), &state.files, &state.cfg.ladder)?;
    answer(state, parent.request).await
}
