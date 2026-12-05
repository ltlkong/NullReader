//! `POST /v1/scrape`.

use std::time::Instant;

use axum::extract::State;
use axum::response::Response;
use nr_shared::api::ScrapeRequest;
use nr_shared::model::Verb;

use super::answer;
use crate::app::AppState;
use crate::helpers::validation;
use crate::services::planning::Rungs;
use crate::services::requests::capabilities;
use nr_shared::http::{ApiError, ApiJson};

/// Validate, check capabilities, create the task; then answer it ([`answer`]).
pub(super) async fn create(
    State(state): State<AppState>,
    ApiJson(req): ApiJson<ScrapeRequest>,
) -> Result<Response, ApiError> {
    let started = Instant::now();
    let req = validation::validate(
        req,
        &state.cfg.limits,
        state.cfg.allow_private_hosts,
        state.cleaner.as_ref(),
    )?;
    capabilities::check(
        &state.directory.snapshot(),
        Rungs::Ladder(&state.cfg.ladder),
        &req.formats,
        &Verb::of(&req.actions),
    )?;
    answer(&state, req, started).await
}
