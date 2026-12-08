//! The client's session of a light step, as every light step uses it: presenting the step's
//! identity (the headers it composes, with the client hints each origin asked for), counting the
//! exit traffic and noting the ways its exit's proxy opens, the same way for any HTTP client, by
//! wrapping the step's client session once.

use std::sync::Arc;

use async_trait::async_trait;
use futures::{StreamExt, TryStreamExt};
use http::HeaderMap;

use super::headers::compose;
use crate::interfaces::bundle::{AskedHints, BrowserIdentity, SessionState};
use crate::interfaces::tool::{HttpRequest, HttpResponse, HttpSession, Requester};
use crate::interfaces::{EngineNotes, ScrapeError, Traffic};

/// The client's session of a light step: each request sent with the headers of the `identity` it
/// presents and the hints its origin asked for (`asked`, kept from each navigation's reply), and
/// what crosses its exit counted into the step's `traffic`, the request as it was handed over, and,
/// through a proxy, each request sent as the step's (`way`, its notes: [`EngineNotes::sending`]).
pub(super) struct StepSession {
    inner: Arc<dyn HttpSession>,
    identity: Arc<BrowserIdentity>,
    asked: Arc<AskedHints>,
    traffic: Traffic,
    way: Option<EngineNotes>,
}

impl StepSession {
    pub(super) fn new(
        inner: Arc<dyn HttpSession>,
        identity: Arc<BrowserIdentity>,
        asked: Arc<AskedHints>,
        traffic: Traffic,
        way: Option<EngineNotes>,
    ) -> Self {
        Self {
            inner,
            identity,
            asked,
            traffic,
            way,
        }
    }
}

#[async_trait]
impl HttpSession for StepSession {
    async fn send(&self, mut req: HttpRequest) -> Result<HttpResponse, ScrapeError> {
        let requester = req.requester;
        req.client_headers = compose(
            &self.identity,
            requester,
            &req.url,
            &self.asked.for_url(&req.url),
        )?;
        self.traffic.cross(request_bytes(&req));
        let mut resp = match &self.way {
            Some(notes) => notes.sending(self.inner.send(req)).await?,
            None => self.inner.send(req).await?,
        };
        self.traffic
            .cross(response_head_bytes(resp.status, &resp.headers));
        let traffic = self.traffic.clone();
        resp.body = resp
            .body
            .inspect_ok(move |chunk| traffic.cross(chunk.len() as u64))
            .boxed();
        if requester == Requester::Navigation {
            self.asked.observe(&resp.final_url, &resp.headers);
        }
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
#[path = "../../../../tests/unit/engine/light/identity/session.rs"]
mod tests;
