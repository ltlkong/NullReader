//! `POST /v1/crawl`.

use std::time::Instant;

use axum::extract::State;
use axum::response::Response;
use nr_shared::api::CrawlRequest;

use super::answer;
use crate::app::AppState;
use crate::services::requests::parents;
use nr_shared::http::{ApiError, ApiJson};

/// Check the request and what its children are asked for, create the parent.
pub(super) async fn create(
    State(state): State<AppState>,
    ApiJson(req): ApiJson<CrawlRequest>,
) -> Result<Response, ApiError> {
    let started = Instant::now();
    let parent = parents::crawl(req, &state.checking())?;
    parent.served(&state.directory.snapshot(), &state.files, &state.cfg.ladder)?;
    answer(&state, parent.request, started).await
}
