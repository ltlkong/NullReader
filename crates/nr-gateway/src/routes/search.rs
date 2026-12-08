//! `POST /v1/search`, the planner's.

use axum::extract::{Request, State};
use axum::response::Response;
use nr_shared::api::{BODY_LIMIT_BYTES, ErrorBody, SearchRequest, TaskView, paths};

use crate::app::AppState;

#[utoipa::path(
    post,
    path = paths::SEARCH,
    operation_id = "search",
    tag = "Search",
    summary = "Search the web",
    description = "Creates a search: it reads the results of `query` from a search engine's result \
        pages (`engine`: `bing`, the default, or `duckduckgo`), one page at a time while the list is \
        short of `limit` and the last page brought new results, each page a scrape task of its own; \
        or asks the third-party search API `engine` names, when the deployment registered one. No \
        result's page is collected.\n\n\
        The finished search answers one artifact, its list, `search` (JSON: `query`, `engine`, and \
        `results`, each its `url`, `title` and `snippet`), as a **storage key**; fetch it with \
        `GET /v1/blobs/{storage_key}`. A search that finds nothing succeeds with an empty list; one that \
        reaches its deadline or its traffic answers what it listed by then; it fails only when its \
        first result page was not collected, or the search API failed.\n\n\
        With `sync: true` (the default) the call waits for the search, as `POST /v1/scrape` waits for \
        its task. If the search is still running when the wait ends, or with `sync: false`, the call \
        answers 202 with the search's id and a `Location` header; poll `GET /v1/tasks/{id}`.",
    request_body = SearchRequest,
    responses(
        (status = 200, description = "Sync: the search finished. `artifacts` has its list, `search`.", body = TaskView),
        (
            status = 202,
            description = "The search is accepted and not finished (async, or a sync wait that ended first). Poll the `Location` URL.",
            body = TaskView,
            headers(("Location" = String, description = "`/v1/tasks/{task_id}`"))
        ),
        (status = 400, description = "The request is not valid: `invalid_query` (`query` not of 1 to 500 characters once trimmed), `invalid_engine` (an engine the deployment does not know; the message lists those it knows), `invalid_limit` (`limit` outside 1 to 50), `invalid_country`, or `invalid_body` (the body is not valid JSON, or does not fit the schema: a field missing, of the wrong type, or one the schema does not have).", body = ErrorBody),
        (status = 413, description = "The request body is too large (`body_too_large`).", body = ErrorBody),
        (status = 415, description = "The body is not `application/json` (`unsupported_media_type`).", body = ErrorBody),
        (status = 422, description = "With `sync: true`, the search failed, its failure blamed on the `request` (task shape with `status: failed`).", body = TaskView),
        (status = 500, description = "Sync: the search failed, its failure blamed on the `service` or the `planner` (task shape with `status: failed`).", body = TaskView),
        (status = 502, description = "Sync: the search failed, its failure blamed on the `site`, the `exit` or the `session` (task shape with `status: failed`); or the gateway cannot reach the planner, or the planner gave no answer (`upstream_unavailable`, in the error shape).", body = TaskView),
        (status = 503, description = "No running scraper or parser can serve the request (`no_scrapers`, `format_unavailable`), a dependency is down (`dependency_unavailable`), or the gateway is overloaded (`overloaded`), all in the error shape; or, with `sync: true`, the search failed because a part of the service it needed, or the search API, was down (task shape with `status: failed`).", body = TaskView),
        (status = 504, description = "Sync: the search's first result page was not collected before its time ran out (task shape with `status: failed`); or the planner did not answer within the gateway's time (`upstream_timeout`, in the error shape).", body = TaskView),
    )
)]
pub(super) async fn create(State(state): State<AppState>, req: Request) -> Response {
    state.planner.forward(req, BODY_LIMIT_BYTES).await
}
