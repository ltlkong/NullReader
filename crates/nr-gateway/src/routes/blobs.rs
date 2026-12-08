//! `GET /v1/blobs/{*storage_key}`, the worker's: a stored object streamed to the client.

use axum::extract::{Request, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use nr_shared::api::{BODY_LIMIT_BYTES, ErrorBody, paths};

use crate::app::AppState;

#[utoipa::path(
    get,
    path = paths::BLOB,
    operation_id = "get_blob",
    tag = "Blobs",
    summary = "Download an artifact",
    description = "Streams the stored content for a storage key. Scrape and task responses never contain \
        content, only storage keys; this is how the content is fetched. The key contains slashes and is \
        used as is in the path, for example `/v1/blobs/a/20261129/t/0/text-a.txt`. A key always refers to the \
        same content. Only artifact keys (`a/...`) are served; any other key is answered as a missing object.",
    params(("key" = String, Path, description = "A `storage_key` from a task's artifacts. May contain slashes.", example = "a/20261129/t/0/text-a.txt")),
    responses(
        (
            status = 200,
            description = "The raw content, as bytes (text or an image, per the artifact's `content_type`). `Content-Type` is the artifact's `content_type`.",
            content_type = "application/octet-stream",
            body = String,
            headers(
                ("Content-Type" = String, description = "Media type of the content."),
                ("Content-Length" = u64, description = "Size of the content in bytes."),
                ("ETag" = String, description = "Entity tag of the stored object, when known."),
                ("Last-Modified" = String, description = "When the stored object was last modified, when known."),
                ("Cache-Control" = String, description = "Always `private, max-age=3600, immutable`."),
            )
        ),
        (status = 400, description = "The key is not a valid storage key (`invalid_storage_key`).", body = ErrorBody),
        (status = 404, description = "No such object, or not an artifact key (`not_found`).", body = ErrorBody),
        (status = 502, description = "The gateway cannot reach the worker, or the worker gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "The gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The worker did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn download(State(state): State<AppState>, req: Request) -> Response {
    sandboxed(state.worker.forward(req, BODY_LIMIT_BYTES).await)
}

/// Scraped content is untrusted: never run it as this origin's page.
pub(crate) fn sandboxed(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
}
