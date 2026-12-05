//! `/v1/proxies`: proxy seed management (create, read, delete).

use axum::extract::{FromRef, Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use nr_shared::model::ProxySeed;
use nr_shared::proxy_pool::{ProxyState, ProxyStatus};

use crate::services::proxy_pool::ProxyService;
use nr_shared::api::{Page, PageQuery, paths};
use nr_shared::http::{ApiError, ApiJson, ApiQuery, page_size};

pub(super) fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    ProxyService: FromRef<S>,
{
    Router::new()
        .route(paths::PROXIES, get(list).post(create))
        .route(paths::PROXY, get(read).delete(delete))
}

/// The seeds a page at a time, in the order of their ids, each with its latest health check and the
/// marks on it now, credentials masked.
async fn list(
    State(proxies): State<ProxyService>,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> Result<Json<Page<ProxyStatus>>, ApiError> {
    let size = page_size(&query)?;
    Ok(Json(proxies.list(query.after.as_deref(), size).await?))
}

/// One seed with its latest health check and the marks on it now, credentials masked.
async fn read(
    State(proxies): State<ProxyService>,
    Path(id): Path<String>,
) -> Result<Json<ProxyStatus>, ApiError> {
    Ok(Json(proxies.get(&id).await?))
}

/// 201 with the stored seed, not checked yet.
async fn create(
    State(proxies): State<ProxyService>,
    ApiJson(seed): ApiJson<ProxySeed>,
) -> Result<(StatusCode, Json<ProxyState>), ApiError> {
    Ok((StatusCode::CREATED, Json(proxies.create(seed).await?)))
}

/// 204, or 404 for an unknown seed.
async fn delete(
    State(proxies): State<ProxyService>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    proxies.delete(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
#[path = "../../tests/unit/routes/proxies.rs"]
mod tests;
