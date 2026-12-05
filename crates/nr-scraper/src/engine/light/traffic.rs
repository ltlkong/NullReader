//! Exit traffic of a light step, counted the same way for any HTTP client by wrapping the step's
//! client session once.

use std::sync::Arc;

use async_trait::async_trait;
use futures::{StreamExt, TryStreamExt};
use http::HeaderMap;

use crate::interfaces::bundle::SessionState;
use crate::interfaces::tool::{HttpRequest, HttpResponse, HttpSession};
use crate::interfaces::{ScrapeError, Traffic};

/// The client's session of a light step, counting what crosses its exit into the step's `traffic`.
pub(super) struct CountedSession {
    inner: Arc<dyn HttpSession>,
    traffic: Traffic,
}

impl CountedSession {
    pub(super) fn new(inner: Arc<dyn HttpSession>, traffic: Traffic) -> Self {
        Self { inner, traffic }
    }
}

#[async_trait]
impl HttpSession for CountedSession {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, ScrapeError> {
        self.traffic.cross(request_bytes(&req));
        let mut resp = self.inner.send(req).await?;
        self.traffic
            .cross(response_head_bytes(resp.status, &resp.headers));
        let traffic = self.traffic.clone();
        resp.body = resp
            .body
            .inspect_ok(move |chunk| traffic.cross(chunk.len() as u64))
            .boxed();
        Ok(resp)
    }

    fn state(&self) -> Result<SessionState, ScrapeError> {
        self.inner.state()
    }

    fn cookies_for(&self, url: &str) -> Result<Vec<(String, String)>, ScrapeError> {
        self.inner.cookies_for(url)
    }
}

/// The bytes of a request as the session is handed it: its head as HTTP/1.1 writes it and its body.
fn request_bytes(req: &HttpRequest) -> u64 {
    let line = req.method.as_str().len() + 1 + req.url.len() + " HTTP/1.1\r\n\r\n".len();
    let own = req
        .client_headers
        .0
        .iter()
        .filter_map(|(name, value)| Some(header_line_bytes(name.as_str(), value.as_ref()?.len())))
        .sum::<u64>();
    let cookie = match req.cookies.as_slice() {
        [] => 0,
        cookies => {
            let pairs = cookies
                .iter()
                .map(|(name, value)| name.len() + 1 + value.len());
            let value = pairs.sum::<usize>() + "; ".len() * (cookies.len() - 1);
            header_line_bytes("cookie", value)
        }
    };
    let body = req.body.as_ref().map_or(0, bytes::Bytes::len);
    (line + body) as u64 + headers_bytes(&req.headers) + own + cookie
}

/// The bytes of a response's head as HTTP/1.1 writes it: its status line and each header line.
fn response_head_bytes(status: u16, headers: &HeaderMap) -> u64 {
    let line = "HTTP/1.1 ".len() + status.to_string().len() + "\r\n\r\n".len();
    line as u64 + headers_bytes(headers)
}

/// Each header line of `headers`, a value its own line.
fn headers_bytes(headers: &HeaderMap) -> u64 {
    headers
        .iter()
        .map(|(name, value)| header_line_bytes(name.as_str(), value.len()))
        .sum()
}

/// `name: value\r\n`.
fn header_line_bytes(name: &str, value: usize) -> u64 {
    (name.len() + ": ".len() + value + "\r\n".len()) as u64
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/light/traffic.rs"]
mod tests;
