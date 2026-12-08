//! `POST /v1/parse`: a parse task made of an uploaded file.

use axum::extract::multipart::MultipartRejection;
use axum::extract::{Multipart, State};
use axum::response::Response;

use super::respond;
use crate::app::AppState;
use crate::helpers::validation;
use crate::services::requests::form;
use nr_shared::http::ApiError;

/// Read and validate the form, match its formats to the running parsers, create the task; then
/// answer it ([`respond`]).
pub(super) async fn create(
    State(state): State<AppState>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Response, ApiError> {
    let form = form::read(multipart).await?;
    let req = validation::upload(form, &state.cfg.limits)?;
    let created = state
        .requests
        .create_parse(req, &state.directory.snapshot())
        .await?;
    respond(&state, created).await
}
