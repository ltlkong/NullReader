//! `GET /v1/capabilities`, the planner's: what can be requested right now.

use axum::extract::{Request, State};
use axum::response::Response;
use nr_shared::api::{BODY_LIMIT_BYTES, CapabilitiesView, ErrorBody, paths};

use crate::app::AppState;

#[utoipa::path(
    get,
    path = paths::CAPABILITIES,
    operation_id = "get_capabilities",
    tag = "Capabilities",
    summary = "What can be requested right now",
    description = "Lists what each running scraper and parser declares (what it accepts and \
        what it outputs), the formats a request can ask for right now, and the limits applied \
        to scrape requests. Formats are named by the scrapers and parsers that make them, each \
        with the extension, content type and text-or-binary nature of its files. A format can be \
        requested when a running scraper outputs it (the document as fetched, for one), or a \
        running parser makes it from a file that scraper outputs. The answer reflects the \
        services that are running at this moment.",
    responses(
        (status = 200, description = "The current capabilities.", body = CapabilitiesView),
        (status = 502, description = "The gateway cannot reach the planner, or the planner gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "The gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The planner did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn get(State(state): State<AppState>, req: Request) -> Response {
    state.planner.forward(req, BODY_LIMIT_BYTES).await
}
