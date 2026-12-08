//! The worker's HTTP API: the internal routes the other services store and read objects by, the
//! public routes the gateway forwards to it as they came, on the public paths, and its own liveness
//! (`GET /healthz`).

mod blobs;
mod proxies;
mod seeds;
mod sessions;
mod tasks;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, put};
use nr_shared::api::paths;
use nr_shared::error::chain;

use crate::app::AppState;
use crate::services::storage::PutError;
use nr_shared::http::{ApiError, health};

pub(crate) fn router(state: AppState) -> Router {
    let internal = Router::new()
        .route(
            paths::INTERNAL_BLOB,
            put(blobs::upload).get(blobs::download).head(blobs::present),
        )
        .route(paths::INTERNAL_SESSION, put(sessions::store))
        // Bodies are streamed straight to object storage; no size cap here.
        .layer(DefaultBodyLimit::disable());
    let public = Router::new()
        .route(paths::TASKS, get(tasks::list))
        .route(paths::TASK, get(tasks::get))
        .route(paths::TASK_DETAIL, get(tasks::detail))
        .route(paths::BLOB, get(blobs::public_download));
    let app = health::router()
        .merge(internal)
        .merge(public)
        .merge(seeds::router())
        .merge(proxies::router())
        .with_state(state);
    nr_shared::http::with_observability(app)
}

/// What an upload that was not stored under `key` is answered.
fn not_stored(key: &str, err: PutError) -> ApiError {
    match err {
        PutError::CutOff(why) => {
            tracing::debug!(key, error = %chain(&*why), "an upload its producer cut off: discarded");
            ApiError::bad_request(
                "body_cut_off",
                "the body was cut off before it was whole: discarded",
            )
        }
        PutError::Store(err) => ApiError::failed(&*err),
    }
}
