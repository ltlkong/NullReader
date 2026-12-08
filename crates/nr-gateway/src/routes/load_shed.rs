//! The HTTP layer the routes are served through, stock tower: admission control, the in-flight
//! limit.

use axum::Router;
use axum::error_handling::HandleErrorLayer;
use tower::limit::GlobalConcurrencyLimitLayer;
use tower::{BoxError, ServiceBuilder};

use nr_shared::http::ApiError;

/// Concurrency limit with load shedding.
pub(crate) fn with_load_shed<S>(router: Router<S>, in_flight: usize) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    router.layer(
        ServiceBuilder::new()
            .layer(HandleErrorLayer::new(overloaded))
            .load_shed()
            .layer(GlobalConcurrencyLimitLayer::new(in_flight)),
    )
}

async fn overloaded(err: BoxError) -> ApiError {
    if err.is::<tower::load_shed::error::Overloaded>() {
        ApiError::unavailable("overloaded", "too many requests in flight, retry later")
    } else {
        ApiError::internal(err.to_string())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/routes/load_shed.rs"]
mod tests;
