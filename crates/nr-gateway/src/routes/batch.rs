//! `POST /v1/batch/scrape`, the planner's.

use axum::extract::{Request, State};
use axum::response::Response;
use nr_shared::api::{BODY_LIMIT_BYTES, BatchScrapeRequest, ErrorBody, TaskView, paths};

use crate::app::AppState;

#[utoipa::path(
    post,
    path = paths::BATCH_SCRAPE,
    operation_id = "batch_scrape",
    tag = "Batch",
    summary = "Scrape a list of pages",
    description = "Creates a batch scrape: each address of `urls` (1 to 1,000) is a scrape task of its own, \
        asked for the request's `formats`, `actions` and `selectors` and planned as `POST /v1/scrape` plans \
        it, with its own `GET /v1/tasks/{id}`; every page runs in `country` when it is given, else in the \
        country its own URL shows, as a scrape's is chosen. An address given twice is a task of its own each \
        time.\n\n\
        The finished batch answers `results`: one entry per address of `urls`, in its order, each what \
        `GET /v1/tasks/{id}` answers for that page's task (its artifacts as **storage keys**, or why it \
        failed); a page still running when the batch ended is listed `running`. The batch succeeds once \
        every page ended and at least one was collected, and fails only when none was, its error the first \
        address's failure; it still answers `results`. A batch that reaches its deadline (`timeout_ms`, else \
        the deployment's time for a batch) or its traffic answers what it got by then.\n\n\
        With `sync: true` (the default) the call waits for the batch, as `POST /v1/scrape` waits for its \
        task. If the batch is still running when the wait ends, or with `sync: false`, the call answers 202 \
        with the batch's id and a `Location` header; poll `GET /v1/tasks/{id}`.",
    request_body = BatchScrapeRequest,
    responses(
        (status = 200, description = "Sync: the batch finished. `results` has every address's page, in the request's order.", body = TaskView),
        (
            status = 202,
            description = "The batch is accepted and not finished (async, or a sync wait that ended first). Poll the `Location` URL.",
            body = TaskView,
            headers(("Location" = String, description = "`/v1/tasks/{task_id}`"))
        ),
        (status = 400, description = "The request is not valid: `invalid_urls` (`urls` holding none or more than 1,000 addresses, or addresses that are not valid; the message names each, by its place in `urls`, with why), `invalid_formats`, `invalid_actions`, `invalid_selectors`, `invalid_timeout` (`timeout_ms` outside 1 to 3,600,000), `invalid_country`, or `invalid_body` (the body is not valid JSON, or does not fit the schema: a field missing, of the wrong type, or one the schema does not have).", body = ErrorBody),
        (status = 413, description = "The request body is too large (`body_too_large`).", body = ErrorBody),
        (status = 415, description = "The body is not `application/json` (`unsupported_media_type`).", body = ErrorBody),
        (status = 422, description = "With `sync: true`, no page was collected, the first address's failure blamed on the `request` (task shape with `status: failed`).", body = TaskView),
        (status = 500, description = "Sync: no page was collected, the first address's failure blamed on the `service` or the `planner` (task shape with `status: failed`).", body = TaskView),
        (status = 502, description = "Sync: no page was collected, the first address's failure blamed on the `site`, the `exit` or the `session` (task shape with `status: failed`); or the gateway cannot reach the planner, or the planner gave no answer (`upstream_unavailable`, in the error shape).", body = TaskView),
        (status = 503, description = "No running scraper or parser can produce the request (`no_scrapers`, `format_unavailable`), a dependency is down (`dependency_unavailable`), or the gateway is overloaded (`overloaded`), all in the error shape; or, with `sync: true`, no page was collected because a part of the service was down (task shape with `status: failed`).", body = TaskView),
        (status = 504, description = "Sync: no page was collected before the time ran out (task shape with `status: failed`); or the planner did not answer within the gateway's time (`upstream_timeout`, in the error shape).", body = TaskView),
    )
)]
pub(super) async fn create(State(state): State<AppState>, req: Request) -> Response {
    state.planner.forward(req, BODY_LIMIT_BYTES).await
}
