//! Forwards a request unchanged to its service and streams the answer back.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody as _};
use axum::extract::Request;
use axum::http::header::{CONNECTION, CONTENT_LENGTH, HOST};
use axum::http::uri::PathAndQuery;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures::StreamExt as _;
use nr_shared::error::chain;

use nr_shared::http::ApiError;

/// The headers of one connection, which a hop does not pass on (RFC 9110, section 7.6.1), besides
/// those `Connection` names.
const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// The client every request is forwarded with, one for the process.
///
/// # Errors
/// When the client cannot be built (its TLS backend cannot start).
pub(crate) fn client() -> reqwest::Result<reqwest::Client> {
    nr_shared::clients::internal_client(reqwest::redirect::Policy::none())
}

/// A service the gateway forwards to.
#[derive(Debug, Clone)]
pub(crate) struct Upstream {
    /// Its name, in the gateway's own answers and logs.
    name: &'static str,
    /// Its address, with no slash at its end: a request's path is added.
    base: Arc<str>,
    /// The process's one client ([`client`]).
    http: reqwest::Client,
    /// The longest the start of its answer is waited for.
    timeout: Duration,
}

impl Upstream {
    /// The service `name` at `base`, reached with `http`, the start of its answers waited for
    /// `timeout` at most.
    pub(crate) fn new(
        name: &'static str,
        base: &str,
        http: reqwest::Client,
        timeout: Duration,
    ) -> Self {
        Self {
            name,
            base: base.trim_end_matches('/').into(),
            http,
            timeout,
        }
    }

    /// `req` sent on, its body `body_limit` bytes at most, and the answer back as it came.
    pub(crate) async fn forward(&self, req: Request, body_limit: usize) -> Response {
        match self.send(req, body_limit).await {
            Ok(answer) => back(answer),
            Err(err) => err.into_response(),
        }
    }

    async fn send(&self, req: Request, body_limit: usize) -> Result<reqwest::Response, ApiError> {
        let (parts, body) = req.into_parts();
        if declared_length(&parts.headers).is_some_and(|len| len > body_limit) {
            return Err(too_large(body_limit));
        }
        let path = parts.uri.path_and_query().map_or("/", PathAndQuery::as_str);
        let mut headers = end_to_end(parts.headers);
        headers.remove(HOST);
        let mut request = self
            .http
            .request(parts.method, format!("{}{path}", self.base))
            .headers(headers);
        let over = Arc::new(AtomicBool::new(false));
        if !body.is_end_stream() {
            request = request.body(limited(body, body_limit, Arc::clone(&over)));
        }
        let answered = tokio::time::timeout(self.timeout, request.send()).await;
        // A body cut at its limit is the request's fault, whatever the service made of what came of
        // it.
        if over.load(Ordering::Acquire) {
            return Err(too_large(body_limit));
        }
        match answered {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(err)) => Err(self.unreachable(&err)),
            Err(_) => Err(self.timed_out()),
        }
    }

    /// The service could not be reached, or gave no answer.
    fn unreachable(&self, err: &reqwest::Error) -> ApiError {
        tracing::error!(upstream = self.name, error = %chain(err), "forwarding failed");
        let message = if err.is_connect() {
            format!("the {} cannot be reached, retry later", self.name)
        } else {
            format!("the {} gave no answer", self.name)
        };
        ApiError::new(StatusCode::BAD_GATEWAY, "upstream_unavailable", message)
    }

    fn timed_out(&self) -> ApiError {
        let ms = self.timeout.as_millis();
        tracing::error!(
            upstream = self.name,
            timeout_ms = ms,
            "no answer within the gateway's time"
        );
        ApiError::new(
            StatusCode::GATEWAY_TIMEOUT,
            "upstream_timeout",
            format!("the {} did not answer within {ms} ms", self.name),
        )
    }
}

/// The service's answer, as it came.
fn back(mut answer: reqwest::Response) -> Response {
    let status = answer.status();
    let headers = end_to_end(std::mem::take(answer.headers_mut()));
    let mut response = Response::new(Body::from_stream(answer.bytes_stream()));
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}

/// `headers` without those of one connection.
fn end_to_end(mut headers: HeaderMap) -> HeaderMap {
    let named: Vec<String> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|name| name.trim().to_owned())
        .collect();
    for name in named
        .iter()
        .map(String::as_str)
        .chain(HOP_BY_HOP.iter().copied())
    {
        headers.remove(name);
    }
    headers
}

/// The body's length as its request declares it.
fn declared_length(headers: &HeaderMap) -> Option<usize> {
    headers.get(CONTENT_LENGTH)?.to_str().ok()?.parse().ok()
}

/// `body` streamed on, `limit` bytes at most.
fn limited(body: Body, limit: usize, over: Arc<AtomicBool>) -> reqwest::Body {
    let mut left = limit;
    reqwest::Body::wrap_stream(body.into_data_stream().map(
        move |chunk| -> Result<Bytes, std::io::Error> {
            let chunk = chunk.map_err(std::io::Error::other)?;
            if chunk.len() > left {
                over.store(true, Ordering::Release);
                return Err(std::io::Error::other(
                    "the request body is larger than its route takes",
                ));
            }
            left -= chunk.len();
            Ok(chunk)
        },
    ))
}

fn too_large(limit: usize) -> ApiError {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        "body_too_large",
        format!("the request body is larger than {limit} bytes"),
    )
}

/// A scripted service the gateway forwards to, on a loopback port.
#[cfg(test)]
#[path = "../../../tests/support/services/forward/upstream.rs"]
pub(crate) mod scripted_upstream;

#[cfg(test)]
#[path = "../../../tests/unit/services/forward/mod.rs"]
mod tests;
