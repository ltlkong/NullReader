//! `POST /v1/parse`, the planner's: a file uploaded to be parsed, its form forwarded as it came.

use axum::extract::{Request, State};
use axum::response::Response;
use nr_shared::api::{ErrorBody, ParseForm, TaskView, UPLOAD_LIMIT_BYTES, paths};

use crate::app::AppState;

#[utoipa::path(
    post,
    path = paths::PARSE,
    operation_id = "parse",
    tag = "Parse",
    summary = "Parse a file",
    description = "Creates a task that parses an uploaded file into the requested formats, as a \
        scrape's parsers parse a page it fetched: any format `GET /v1/capabilities` lists that a \
        running parser makes of a file of its kind (a document, JSON, a text or a page), or the \
        deployment's default formats when none is named. The file has no address: a page's \
        relative links are kept as written, and what is made of it names no address of its own.\n\n\
        The body is a `multipart/form-data` form, at most 64 MiB in all: one `file` part, whose own \
        `Content-Type` (and its `charset`) and file name tell what it is; a `formats` part for each \
        format asked (`-F formats=<a format> -F formats=<another>`; none: the deployment's default \
        formats); and `sync` and `timeout_ms` parts, as a scrape's fields. A part the form does not \
        take is refused. What the file is is told by its part's `Content-Type` when that names a \
        type that is not generic, else by its file name's extension, else by its bytes.\n\n\
        The response never contains the formats made. It contains a **storage key for each \
        requested format**; fetch the content with `GET /v1/blobs/{storage_key}`. With `sync: \
        true` (the default) the call waits for the task, as a scrape's does; else, or when the wait \
        ends first, it answers 202 with the task id and a `Location` header; poll \
        `GET /v1/tasks/{id}`.",
    request_body(content = ParseForm, content_type = "multipart/form-data"),
    responses(
        (status = 200, description = "Sync: the task succeeded. `artifacts` has a storage key per requested format.", body = TaskView),
        (
            status = 202,
            description = "The task is accepted and not finished (async, or a sync wait that ended first). Poll the `Location` URL.",
            body = TaskView,
            headers(("Location" = String, description = "`/v1/tasks/{task_id}`"))
        ),
        (status = 400, description = "The form is not valid: `invalid_formats` (no formats named and no default, or a format no running parser makes of a file of the kind uploaded: `<format> is not made of a file of the kind <kind>`), `invalid_timeout` (`timeout_ms` outside 1 to 3,600,000), or `invalid_body` (the form does not read, has no `file` part, has a part it does not take or one given twice but `formats`, or a value that does not read).", body = ErrorBody),
        (status = 413, description = "The form is larger than 64 MiB (`body_too_large`).", body = ErrorBody),
        (status = 415, description = "The body is not `multipart/form-data` (`unsupported_media_type`).", body = ErrorBody),
        (status = 500, description = "Sync: the task failed because a parser broke, or the file did not read (reason `parser`; task shape with `status: failed`).", body = TaskView),
        (status = 502, description = "The gateway cannot reach the planner, or the planner gave no answer (`upstream_unavailable`, in the error shape).", body = ErrorBody),
        (status = 503, description = "No running producer makes a format asked (`format_unavailable`; the message lists the formats available now of a file of the kind uploaded), a dependency is down (`dependency_unavailable`), or the gateway is overloaded (`overloaded`), all in the error shape; or, with `sync: true`, the task failed because a part of the service it needed was down (task shape with `status: failed`).", body = TaskView),
        (status = 504, description = "Sync: the task ended at its deadline (`ended` `deadline`; task shape with `status: failed`), its error naming the parses still pending; or the planner did not answer within the gateway's time (`upstream_timeout`, in the error shape).", body = TaskView),
    )
)]
pub(super) async fn create(State(state): State<AppState>, req: Request) -> Response {
    state.planner.forward(req, UPLOAD_LIMIT_BYTES).await
}
