//! `GET /v1/tasks`, `GET /v1/tasks/{id}` and `GET /v1/tasks/{id}/detail`, the worker's.

use axum::extract::{Request, State};
use axum::response::Response;
use nr_shared::api::{
    BODY_LIMIT_BYTES, ErrorBody, Page, PageQuery, TaskDetail, TaskSummary, TaskView, paths,
};

use crate::app::AppState;

/// The tasks a page at a time, newest first.
#[utoipa::path(
    get,
    path = paths::TASKS,
    operation_id = "list_tasks",
    tag = "Tasks",
    summary = "List tasks",
    description = "Lists every task, a crawl's or a map's pages among them, newest first, a page at a time: \
        ask with `limit` (1 to 1,000, 100 when left out) and, for every page after the first, `after`, \
        the `next` of the page before; `next` is null on the last page. Tasks made while you page do not \
        move the pages that follow. Each task is shown by what its record holds: its type, its URL, its \
        parent, its status (`todo` until it finished, then `success` or `failed`), when it was accepted \
        and finished, and why it failed. Its artifacts are not listed; read them with `GET /v1/tasks/{id}`.",
    params(PageQuery),
    responses(
        (status = 200, description = "A page of tasks, newest first.", body = Page<TaskSummary>),
        (status = 400, description = "The query is not valid: `invalid_limit` (`limit` outside 1 to 1,000), `invalid_after` (`after` is no `next` a page gave), or `invalid_query` (a parameter of the wrong type, or one the query does not have).", body = ErrorBody),
        (status = 502, description = "The gateway cannot reach the worker, or the worker gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "Postgres is unavailable (`dependency_unavailable`) or the gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The worker did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn list(State(state): State<AppState>, req: Request) -> Response {
    state.worker.forward(req, BODY_LIMIT_BYTES).await
}

/// Status, and for finished tasks the artifacts (storage keys) or the failure.
#[utoipa::path(
    get,
    path = paths::TASK,
    operation_id = "get_task",
    tag = "Tasks",
    summary = "Get a task",
    description = "Returns the status of a task. A finished task lists its artifacts as storage keys, \
        or the failure. The response is 200 whenever the task exists, whatever the task's own outcome: \
        check `status`. The artifact content is not in the response; fetch it with \
        `GET /v1/blobs/{storage_key}`.",
    params(("id" = uuid::Uuid, Path, description = "The `task_id` returned by `POST /v1/scrape`.")),
    responses(
        (status = 200, description = "The task, in any state.", body = TaskView),
        (status = 400, description = "`id` is not a UUID (`invalid_task_id`).", body = ErrorBody),
        (status = 404, description = "No such task (`not_found`).", body = ErrorBody),
        (status = 502, description = "The gateway cannot reach the worker, or the worker gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "Postgres or Valkey is unavailable (`dependency_unavailable`) or the gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The worker did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn get(State(state): State<AppState>, req: Request) -> Response {
    state.worker.forward(req, BODY_LIMIT_BYTES).await
}

/// What happened in a task, step by step.
#[utoipa::path(
    get,
    path = paths::TASK_DETAIL,
    operation_id = "get_task_detail",
    tag = "Tasks",
    summary = "Get a task's detail",
    description = "Returns what happened in a task: the request as accepted, the plan (the routes set in \
        the pools, in the order set, each with its scraper kind, proxy seed, session, when it was \
        offered and its timeout) and every step that ran: which \
        scraper instance ran it, the proxy seed it went out through, what the page was judged to be, \
        its outcome, the parses of the document it stored and how long each phase took, and which \
        producer stored each result. While the task runs, the answer is read from its live data \
        (`source: live`): the steps that reported so far, and under `in_progress` the steps still \
        waiting for a scraper or running; once it is recorded, from the stored task \
        (`source: stored`), in the same shape. Times named `*_at_ms` are unix milliseconds (UTC); \
        other `*_ms` are durations. Proxy addresses and credentials, cookies and session bundles are \
        never part of the answer.",
    params(("id" = uuid::Uuid, Path, description = "The `task_id` returned by `POST /v1/scrape`.")),
    responses(
        (status = 200, description = "The task's detail, in any state.", body = TaskDetail),
        (status = 400, description = "`id` is not a UUID (`invalid_task_id`).", body = ErrorBody),
        (status = 404, description = "No such task (`not_found`).", body = ErrorBody),
        (status = 500, description = "The task's live data holds no status (`internal`).", body = ErrorBody),
        (status = 502, description = "The gateway cannot reach the worker, or the worker gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "Postgres or Valkey is unavailable (`dependency_unavailable`) or the gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The worker did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn detail(State(state): State<AppState>, req: Request) -> Response {
    state.worker.forward(req, BODY_LIMIT_BYTES).await
}
