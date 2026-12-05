//! Read task results and bounded UTF-8 artifact chunks for tool replies.

use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, header};
use axum::response::Response;
use futures::StreamExt as _;
use nr_shared::api::{ArtifactView, BODY_LIMIT_BYTES, TaskView, paths};
use nr_shared::model::TaskStatus;
use nr_shared::storage_key;
use rmcp::model::{CallToolResult, ContentBlock};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep, timeout, timeout_at};
use uuid::Uuid;

use crate::app::AppState;
use crate::services::forward::Upstream;

const RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const CHUNK_BYTES: usize = 24 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_WAIT_MS: u16 = 15_000;

type ToolResult<T> = Result<T, Value>;

pub(super) async fn create(
    state: &AppState,
    path: &str,
    body: Value,
    wait_ms: u16,
) -> CallToolResult {
    match request_json(&state.planner, path, Some(body)).await {
        Ok(task) => task_result(&state.worker, task, wait_ms).await,
        Err(err) => CallToolResult::structured_error(err),
    }
}

pub(super) async fn get(worker: &Upstream, id: Uuid, wait_ms: u16) -> CallToolResult {
    match request_json(worker, &paths::task(id), None).await {
        Ok(task) => task_result(worker, task, wait_ms).await,
        Err(err) => CallToolResult::structured_error(err),
    }
}

pub(super) async fn capabilities(planner: &Upstream) -> CallToolResult {
    match request_json(planner, paths::CAPABILITIES, None).await {
        Ok(capabilities) => CallToolResult::structured(capabilities),
        Err(err) => CallToolResult::structured_error(err),
    }
}

async fn task_result(worker: &Upstream, mut task: TaskView, wait_ms: u16) -> CallToolResult {
    let mut metadata = json!({});
    let deadline = Instant::now() + Duration::from_millis(u64::from(wait_ms.min(MAX_WAIT_MS)));
    let path = paths::task(task.task_id);
    let mut interval = Duration::from_millis(250);
    while !task.status.is_terminal() && Instant::now() + interval < deadline {
        sleep(interval).await;
        match timeout_at(deadline, request_json(worker, &path, None)).await {
            Ok(Ok(updated)) => task = updated,
            Ok(Err(err)) => {
                metadata["wait_error"] = err;
                break;
            }
            Err(_) => break,
        }
        interval = (interval * 2).min(Duration::from_secs(1));
    }
    metadata["task"] = json!(task);
    if task.status == TaskStatus::Failed {
        return CallToolResult::structured_error(metadata);
    }
    if let Some(artifact) = inline_artifact(&task) {
        match chunk(worker, &artifact.storage_key, 0).await {
            Ok((text, info)) => {
                metadata["artifact"] = info;
                return content(text, metadata);
            }
            Err(err) => metadata["artifact_error"] = err,
        }
    }
    CallToolResult::structured(metadata)
}

fn inline_artifact(task: &TaskView) -> Option<&ArtifactView> {
    if task.status != TaskStatus::Success {
        return None;
    }
    task.artifacts
        .iter()
        .find(|artifact| artifact.format.as_str() == "markdown")
        .or_else(|| match task.artifacts.as_slice() {
            [artifact] if text_type(&artifact.content_type) => Some(artifact),
            _ => None,
        })
}

pub(super) async fn read(worker: &Upstream, key: &str, offset: u64) -> CallToolResult {
    match chunk(worker, key, offset).await {
        Ok((text, info)) => content(text, json!({"artifact": info})),
        Err(err) => CallToolResult::structured_error(err),
    }
}

fn content(text: String, metadata: Value) -> CallToolResult {
    let mut result = CallToolResult::success(vec![
        ContentBlock::text(text),
        ContentBlock::text(metadata.to_string()),
    ]);
    result.structured_content = Some(metadata);
    result
}

async fn chunk(worker: &Upstream, key: &str, offset: u64) -> ToolResult<(String, Value)> {
    if !storage_key::is_artifact(key) || !storage_key::is_valid(key) {
        return Err(problem(
            "invalid_storage_key",
            "use a storage key returned by a task",
        ));
    }
    timeout(IO_TIMEOUT, read_chunk(worker, key, offset))
        .await
        .map_err(|_| problem("artifact_timeout", "artifact read timed out"))?
}

async fn read_chunk(worker: &Upstream, key: &str, offset: u64) -> ToolResult<(String, Value)> {
    let response = request(worker, &paths::blob(key), None).await;
    if !response.status().is_success() {
        return Err(response_error(response).await);
    }
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|header| header.to_str().ok())
        .unwrap_or("")
        .to_owned();
    if !text_type(&content_type) {
        return Err(json!({
            "code": "binary_artifact", "message": "Download this artifact with the blob API.",
            "blob_path": paths::blob(key), "content_type": content_type,
        }));
    }
    let mut stream = response.into_body().into_data_stream();
    let mut skip = offset;
    let mut bytes = Vec::new();
    while let Some(part) = stream.next().await {
        let part =
            part.map_err(|_| problem("artifact_read_failed", "artifact stream ended early"))?;
        let start = skip.min(part.len() as u64) as usize;
        skip -= start as u64;
        let take = (CHUNK_BYTES + 1 - bytes.len()).min(part.len() - start);
        bytes.extend_from_slice(&part[start..start + take]);
        if bytes.len() > CHUNK_BYTES {
            break;
        }
    }
    if skip != 0 {
        return Err(problem(
            "invalid_offset",
            "offset is past the end of the artifact",
        ));
    }
    let more = bytes.len() > CHUNK_BYTES;
    bytes.truncate(CHUNK_BYTES);
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(err) if more && err.error_len().is_none() => {
            // Leave an incomplete character for the next request.
            std::str::from_utf8(&bytes[..err.valid_up_to()]).expect("UTF-8 prefix")
        }
        Err(_) => {
            return Err(problem(
                "invalid_utf8",
                "the bytes or requested offset are not valid UTF-8",
            ));
        }
    };
    Ok((
        text.to_owned(),
        json!({
            "storage_key": key, "content_type": content_type, "blob_path": paths::blob(key),
            "offset": offset, "next_offset": more.then(|| offset + text.len() as u64),
        }),
    ))
}

fn text_type(content_type: &str) -> bool {
    let media = content_type.split(';').next().unwrap_or_default().trim();
    media.starts_with("text/") || media == "application/json" || media.ends_with("+json")
}

async fn request_json<T: DeserializeOwned>(
    upstream: &Upstream,
    path: &str,
    body: Option<Value>,
) -> ToolResult<T> {
    timeout(IO_TIMEOUT, async {
        let response = request(upstream, path, body).await;
        if !response.status().is_success() {
            return Err(response_error(response).await);
        }
        let bytes = to_bytes(response.into_body(), RESPONSE_BYTES)
            .await
            .map_err(|_| {
                problem(
                    "upstream_response_unreadable",
                    "response exceeded the MCP limit or ended early",
                )
            })?;
        serde_json::from_slice(&bytes).map_err(|_| {
            problem(
                "invalid_upstream_response",
                "service returned unexpected JSON",
            )
        })
    })
    .await
    .map_err(|_| {
        problem(
            "upstream_timeout",
            "service did not answer within the MCP request budget",
        )
    })?
}

async fn request(upstream: &Upstream, path: &str, body: Option<Value>) -> Response {
    let builder = Request::builder().uri(path);
    let request = match body {
        Some(body) => builder
            .method(Method::POST)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => builder.method(Method::GET).body(Body::empty()),
    }
    .expect("fixed API path and validated identifiers");
    upstream.forward(request, BODY_LIMIT_BYTES).await
}

async fn response_error(response: Response) -> Value {
    let status = response.status().as_u16();
    let body = to_bytes(response.into_body(), BODY_LIMIT_BYTES)
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    json!({"code": "upstream_error", "http_status": status, "response": body})
}

pub(super) fn error(code: &str, message: &str) -> CallToolResult {
    CallToolResult::structured_error(problem(code, message))
}

fn problem(code: &str, message: &str) -> Value {
    json!({"code": code, "message": message})
}
