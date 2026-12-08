//! Seed data, whatever its kind.

use axum::extract::{DefaultBodyLimit, FromRef, Path, State};
use axum::routing::{get, put};
use axum::{Json, Router};
use nr_shared::api::{Page, PageQuery, SET_LIMIT_BYTES, paths};
use nr_shared::seed::{NamedSet, SetApplied, SetUpload};

use crate::services::seeds::{ListError, SeedService, check_name, fetched_kind};
use nr_shared::http::{ApiError, ApiJson, ApiQuery, invalid_after, page_size};

pub(super) fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    SeedService: FromRef<S>,
{
    Router::new()
        .route(paths::SEEDS, get(list))
        .route(paths::SEED_SET, put(replace))
        .layer(DefaultBodyLimit::max(SET_LIMIT_BYTES))
}

/// A kind's sets as stored, in their order, a page at a time.
async fn list(
    State(seeds): State<SeedService>,
    Path(kind): Path<String>,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<Page<NamedSet>>, ApiError> {
    check_name("kind", &kind)?;
    let size = page_size(&query)?;
    match seeds.list(&kind, query.after.as_deref(), size).await {
        Ok(page) => Ok(Json(page)),
        Err(ListError::NotStored) => Err(ApiError::not_found(format!(
            "no seed set of the kind {kind:?} is stored"
        ))),
        Err(ListError::Fetched) => Err(fetched_kind(&kind)),
        Err(ListError::NoSuchAfter) => Err(invalid_after(
            query.after.as_deref().unwrap_or_default(),
            "the kind's sets",
        )),
        Err(ListError::Store(err)) => Err(ApiError::dependency("valkey", &err)),
    }
}

/// One whole set of a kind replaced by the upload, as given.
async fn replace(
    State(seeds): State<SeedService>,
    Path((kind, set)): Path<(String, String)>,
    ApiJson(upload): ApiJson<SetUpload>,
) -> Result<Json<SetApplied>, ApiError> {
    Ok(Json(seeds.replace(&kind, &set, upload).await?))
}

#[cfg(test)]
#[path = "../../tests/unit/routes/seeds.rs"]
mod tests;
