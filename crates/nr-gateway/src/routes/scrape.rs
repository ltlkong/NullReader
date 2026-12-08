//! `POST /v1/scrape`, the planner's.

use axum::extract::{Request, State};
use axum::response::Response;
use nr_shared::api::{BODY_LIMIT_BYTES, ErrorBody, ScrapeRequest, TaskView, paths};

use crate::app::AppState;

#[utoipa::path(
    post,
    path = paths::SCRAPE,
    operation_id = "scrape",
    tag = "Scrape",
    summary = "Scrape a page",
    description = "Creates a task that fetches a page and produces the requested formats: any format \
        `GET /v1/capabilities` lists, or the deployment's default formats when none is named.\n\n\
        The response never contains page content. It contains a **storage key for each requested format**; \
        fetch the content with `GET /v1/blobs/{storage_key}`.\n\n\
        With `sync: true` (the default) the call waits for the task: when it finishes, the response \
        is the finished task (200 on success; on failure a status that says whose fault it was, see below). \
        If the task is still running when the wait ends, or with `sync: false`, the call answers \
        202 with the task id and a `Location` header; poll `GET /v1/tasks/{id}`.",
    request_body = ScrapeRequest,
    responses(
        (status = 200, description = "Sync: the task succeeded. `artifacts` has a storage key per requested format.", body = TaskView),
        (
            status = 202,
            description = "The task is accepted and not finished (async, or a sync wait that ended first). Poll the `Location` URL.",
            body = TaskView,
            headers(("Location" = String, description = "`/v1/tasks/{task_id}`"))
        ),
        (status = 400, description = "The request is not valid: `invalid_url` (no absolute http or https URL), `forbidden_host`, `refused_url` (the URL cleaning rules refuse it: a provider names the whole address as tracking, or a redirect wrapper carries no address; the message says which), `invalid_formats` (no formats named and no default), `invalid_actions`, `invalid_timeout` (`timeout_ms` outside 1 to 3,600,000), `invalid_max_age` (`max_age_ms` above `results.keep_days` in ms), `invalid_country`, or `invalid_body` (the body is not valid JSON, or does not fit the schema: a field missing, of the wrong type, or one the schema does not have).", body = ErrorBody),
        (status = 413, description = "The request body is too large (`body_too_large`).", body = ErrorBody),
        (status = 415, description = "The body is not `application/json` (`unsupported_media_type`).", body = ErrorBody),
        (status = 422, description = "With `sync: true`, the task failed because of the request itself, its failure blamed on the `request` (a page that does not exist, a host that does not resolve; task shape with `status: failed`).", body = TaskView),
        (status = 500, description = "Sync: the task failed because the service broke (blame `service`, other than a part of it being down, or `planner`: its traffic spent, a warm page gone, a step stopped; task shape with `status: failed`).", body = TaskView),
        (status = 502, description = "Sync: the task failed because of the site, the proxy, the session or the network (blame `site`, `exit` or `session`: refused, unreachable, an upstream error; task shape with `status: failed`); or the gateway cannot reach the planner, or the planner gave no answer (`upstream_unavailable`, in the error shape).", body = TaskView),
        (status = 503, description = "No running scraper or parser can produce the request (`no_scrapers`, `format_unavailable` (a format no running producer serves; the message lists those available now), `actions_unavailable`, `capability_unavailable`), a dependency is down (`dependency_unavailable`; past a sync wait, with the created task's `task_id` to poll), or the gateway is overloaded (`overloaded`), all in the error shape; or, with `sync: true`, the task failed because a part of the service it needed was down (reason `unavailable` or `storage`; task shape with `status: failed`).", body = TaskView),
        (status = 504, description = "Sync: the task ended at its deadline, or no route could be done in the time it had left (`ended` `deadline` or `out_of_time`; task shape with `status: failed`): its error is what it was still waiting on (reason `timeout`, `waited_on` naming it), or, with nothing left pending, its last route's failure, its message saying first that the deadline passed after it; or the planner did not answer within the gateway's time (`upstream_timeout`, in the error shape).", body = TaskView),
    )
)]
pub(super) async fn create(State(state): State<AppState>, req: Request) -> Response {
    state.planner.forward(req, BODY_LIMIT_BYTES).await
}
