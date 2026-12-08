use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use nr_shared::storage::StoredBundle;
use nr_shared::storage::key::is_session;
use serde::Deserialize;

use super::not_stored;
use crate::services::sessions::SessionBundles;
use nr_shared::http::ApiError;

#[derive(Deserialize)]
pub(super) struct StoreParams {
    /// How long (ms) the bundle is to be kept.
    keep_ms: u64,
}

/// Store a session bundle under the key its scraper generated; the worker says when it will delete
/// it.
pub(super) async fn store(
    State(sessions): State<SessionBundles>,
    Path(key): Path<String>,
    Query(params): Query<StoreParams>,
    body: Body,
) -> Result<Json<StoredBundle>, ApiError> {
    if !is_session(&key) {
        return Err(ApiError::bad_request(
            "invalid_storage_key",
            "not a session bundle's storage key",
        ));
    }
    let stored = sessions
        .store(&key, params.keep_ms, body.into_data_stream())
        .await
        .map_err(|err| not_stored(&key, err))?;
    Ok(Json(stored))
}
