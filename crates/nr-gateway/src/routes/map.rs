//! `POST /v1/map`, the planner's.

use axum::extract::{Request, State};
use axum::response::Response;
use nr_shared::api::{BODY_LIMIT_BYTES, ErrorBody, MapRequest, TaskView, paths};

use crate::app::AppState;

#[utoipa::path(
    post,
    path = paths::MAP,
    operation_id = "map",
    tag = "Map",
    summary = "List a site's addresses",
    description = "Creates a map: it lists the addresses of the site of `url`, from its start page's links \
        and the site's sitemaps, within the scope (`under`, `include_subdomains`), those holding `search` \
        when given, at most `limit` of them. No page of them is collected.\n\n\
        The finished map answers one artifact, its list, `map` (JSON: `url`, `widened_to`, `total`, \
        `more`, and the addresses, each `links[].url` and, for one the start page linked, the link's \
        words as `links[].title`), as a **storage key**; fetch it with `GET /v1/blobs/{storage_key}`. \
        A map that reaches its deadline or its traffic answers what it listed by then; it fails only \
        when it found no address.\n\n\
        With `sync: true` (the default) the call waits for the map, as `POST /v1/scrape` waits for its \
        task. If the map is still running when the wait ends, or with `sync: false`, the call answers 202 \
        with the map's id and a `Location` header; poll `GET /v1/tasks/{id}`.",
    request_body = MapRequest,
    responses(
        (status = 200, description = "Sync: the map finished. `artifacts` has its list, `map`.", body = TaskView),
        (
            status = 202,
            description = "The map is accepted and not finished (async, or a sync wait that ended first). Poll the `Location` URL.",
            body = TaskView,
            headers(("Location" = String, description = "`/v1/tasks/{task_id}`"))
        ),
        (status = 400, description = "The request is not valid: `invalid_url`, `forbidden_host`, `refused_url`, `invalid_limit` (`limit` outside 1 to 100,000), `invalid_search` (`search` not of 1 to 200 characters once trimmed), `invalid_under` (`under` is not `url` itself or a level above it on its host; the message lists the levels), `invalid_timeout` (`timeout_ms` outside 1 to 3,600,000), `invalid_country`, or `invalid_body` (the body is not valid JSON, or does not fit the schema: a field missing, of the wrong type, or one the schema does not have).", body = ErrorBody),
        (status = 413, description = "The request body is too large (`body_too_large`).", body = ErrorBody),
        (status = 415, description = "The body is not `application/json` (`unsupported_media_type`).", body = ErrorBody),
        (status = 422, description = "With `sync: true`, the map found no address, its failure blamed on the `request` (task shape with `status: failed`).", body = TaskView),
        (status = 500, description = "Sync: the map found no address, its failure blamed on the `service` or the `planner` (task shape with `status: failed`).", body = TaskView),
        (status = 502, description = "Sync: the map found no address, its failure blamed on the `site`, the `exit` or the `session` (task shape with `status: failed`); or the gateway cannot reach the planner, or the planner gave no answer (`upstream_unavailable`, in the error shape).", body = TaskView),
        (status = 503, description = "No running scraper or parser can serve the request (`no_scrapers`, `format_unavailable`), a dependency is down (`dependency_unavailable`), or the gateway is overloaded (`overloaded`), all in the error shape; or, with `sync: true`, the map found no address because a part of the service it needed was down (task shape with `status: failed`).", body = TaskView),
        (status = 504, description = "Sync: the map found no address before its time ran out (task shape with `status: failed`); or the planner did not answer within the gateway's time (`upstream_timeout`, in the error shape).", body = TaskView),
    )
)]
pub(super) async fn create(State(state): State<AppState>, req: Request) -> Response {
    state.planner.forward(req, BODY_LIMIT_BYTES).await
}
