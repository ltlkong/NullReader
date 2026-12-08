//! `POST /v1/crawl`, the planner's.

use axum::extract::{Request, State};
use axum::response::Response;
use nr_shared::api::{BODY_LIMIT_BYTES, CrawlRequest, ErrorBody, TaskView, paths};

use crate::app::AppState;

#[utoipa::path(
    post,
    path = paths::CRAWL,
    operation_id = "crawl",
    tag = "Crawl",
    summary = "Crawl a site from a page",
    description = "Creates a crawl: it collects the page `url` and the pages of its site found from it, by \
        their links and the site's sitemaps, within the scope (`under`, `include_subdomains`), `max_depth` \
        links from `url`, `include` and `exclude`, at most `limit` of them, keeping to the site's robots.txt \
        unless `ignore_robots` is true. Each page is a scrape task of \
        its own, with its own `GET /v1/tasks/{id}`, producing the requested formats as a scrape does.\n\n\
        The finished crawl answers its `pages`, in the order they ended: each its task id, its address as \
        asked and as it replied, and a **storage key for each requested format**; fetch the content with \
        `GET /v1/blobs/{storage_key}`. A page that failed is only counted, in the crawl's closing words \
        (the last of its plan's notes, which `GET /v1/tasks/{id}/detail` shows). A crawl that reaches its \
        deadline or its traffic answers what it collected by then; it fails only when its start page was \
        not collected.\n\n\
        With `sync: true` (the default) the call waits for the crawl, as `POST /v1/scrape` waits for its \
        task. If the crawl is still running when the wait ends, or with `sync: false`, the call answers \
        202 with the crawl's id and a `Location` header; poll `GET /v1/tasks/{id}`.",
    request_body = CrawlRequest,
    responses(
        (status = 200, description = "Sync: the crawl finished. `pages` has each page collected with a storage key per requested format.", body = TaskView),
        (
            status = 202,
            description = "The crawl is accepted and not finished (async, or a sync wait that ended first). Poll the `Location` URL.",
            body = TaskView,
            headers(("Location" = String, description = "`/v1/tasks/{task_id}`"))
        ),
        (status = 400, description = "The request is not valid: `invalid_url`, `forbidden_host`, `refused_url`, `invalid_formats`, `invalid_limit` (`limit` outside 1 to 1,000), `invalid_patterns` (`include` or `exclude` holding more than 50 patterns, one not of 1 to 1,000 characters, or one that does not compile; the message says which and why), `invalid_under` (`under` is not `url` itself or a level above it on its host; the message lists the levels), `invalid_timeout` (`timeout_ms` outside 1 to 3,600,000), `invalid_country`, or `invalid_body` (the body is not valid JSON, or does not fit the schema: a field missing, of the wrong type, or one the schema does not have).", body = ErrorBody),
        (status = 413, description = "The request body is too large (`body_too_large`).", body = ErrorBody),
        (status = 415, description = "The body is not `application/json` (`unsupported_media_type`).", body = ErrorBody),
        (status = 422, description = "With `sync: true`, the crawl failed because its start page failed by the request itself, its failure blamed on the `request`, among them a start page the site's robots.txt disallows (task shape with `status: failed`).", body = TaskView),
        (status = 500, description = "Sync: the crawl failed because its start page failed by the service breaking (task shape with `status: failed`).", body = TaskView),
        (status = 502, description = "Sync: the crawl failed because its start page failed by the site, the exit or the session (task shape with `status: failed`); or the gateway cannot reach the planner, or the planner gave no answer (`upstream_unavailable`, in the error shape).", body = TaskView),
        (status = 503, description = "No running scraper or parser can produce the request (`no_scrapers`, `format_unavailable`), a dependency is down (`dependency_unavailable`), or the gateway is overloaded (`overloaded`), all in the error shape; or, with `sync: true`, the crawl failed because a part of the service its start page needed was down (task shape with `status: failed`).", body = TaskView),
        (status = 504, description = "Sync: the crawl failed because its start page's time ran out (task shape with `status: failed`); or the planner did not answer within the gateway's time (`upstream_timeout`, in the error shape).", body = TaskView),
    )
)]
pub(super) async fn create(State(state): State<AppState>, req: Request) -> Response {
    state.planner.forward(req, BODY_LIMIT_BYTES).await
}
