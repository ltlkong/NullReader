//! One step's session on its visitor's connections: every request with the same browser transport,
//! proxy and cookie jar, bounded by the step deadline.

use std::sync::Arc;

use async_trait::async_trait;
use futures::StreamExt;
use http::{HeaderMap, Uri, Version};
use nr_scraper::interfaces::ScrapeError;
use nr_scraper::interfaces::bundle::SessionState;
use nr_scraper::interfaces::tool::{ClientHeaders, HttpRequest, HttpResponse, HttpSession};
use nr_shared::time::Clock;
use wreq::cookie::{CookieStore, Cookies};
use wreq::header::OrigHeaderMap;

use super::connections::Guard;
use super::cookies::{SessionJar, WithRequesterCookies, now_secs, requester_pairs};
use super::errors;

pub(super) struct WreqSession {
    /// The visitor's client, its connections.
    client: wreq::Client,
    /// What its connector is told.
    guard: Arc<Guard>,
    /// What the session's requests are sent as: the browser's transport.
    emulation: wreq::Emulation,
    jar: Arc<SessionJar>,
    proxy: Option<wreq::Proxy>,
    deadline: tokio::time::Instant,
    /// The step's clock, the one its cookies expire by.
    clock: Clock,
}

/// The headers the client writes and the order of every header.
fn ordered(client: &ClientHeaders) -> (HeaderMap, OrigHeaderMap) {
    let (mut headers, mut order) = (HeaderMap::new(), OrigHeaderMap::new());
    for (name, value) in &client.0 {
        order.insert(name.clone());
        if let Some(value) = value {
            headers.append(name.clone(), value.clone());
        }
    }
    (headers, order)
}

impl WreqSession {
    pub(super) fn new(
        client: wreq::Client,
        guard: Arc<Guard>,
        emulation: wreq::Emulation,
        jar: Arc<SessionJar>,
        proxy: Option<wreq::Proxy>,
        deadline: tokio::time::Instant,
        clock: Clock,
    ) -> Self {
        Self {
            client,
            guard,
            emulation,
            jar,
            proxy,
            deadline,
            clock,
        }
    }

    /// The emulation for one request.
    fn emulation_for(&self, req: &HttpRequest) -> wreq::Emulation {
        let mut emulation = self.emulation.clone();
        (emulation.headers, emulation.orig_headers) = ordered(&req.client_headers);
        emulation
    }
}

#[async_trait]
impl HttpSession for WreqSession {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, ScrapeError> {
        let emulation = self.emulation_for(&req);
        // The requester's cookies go to its address's host, or the request fails, naming why.
        let cookies: Arc<dyn CookieStore> = if req.cookies.is_empty() {
            self.jar.clone()
        } else {
            let unsent = |why: String| ScrapeError::engine("the requester's cookies", why);
            let host = req
                .url
                .parse::<Uri>()
                .ok()
                .and_then(|u| u.host().map(str::to_string))
                .ok_or_else(|| unsent(format!("the address {} names no host", req.url)))?;
            Arc::new(WithRequesterCookies {
                jar: self.jar.clone(),
                host,
                cookies: requester_pairs(req.cookies).map_err(unsent)?,
            })
        };
        // No conditional-cache validators are ever added: a warm session would otherwise get an
        // empty 304.
        let remaining = self
            .deadline
            .saturating_duration_since(tokio::time::Instant::now());
        let mut request = self
            .client
            .request(req.method, req.url.as_str())
            .emulation(emulation)
            .headers(req.headers)
            .cookie_provider(cookies)
            .timeout(remaining);
        if let Some(body) = req.body {
            request = request.body(body);
        }
        if let Some(proxy) = &self.proxy {
            request = request.proxy(proxy.clone());
        }

        // A request kept to the connections open makes none, its redirects' neither.
        let kept_only = req.kept_only.then(|| self.guard.kept_only());
        let resp = request.send().await.map_err(errors::to_scrape_error)?;
        drop(kept_only);
        let headers_at = tokio::time::Instant::now();
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let final_url = resp.uri().to_string();
        let body = resp
            .bytes_stream()
            .map(|chunk| chunk.map_err(errors::to_scrape_error))
            .boxed();
        Ok(HttpResponse {
            status,
            headers,
            final_url,
            headers_at,
            body,
        })
    }

    fn state(&self) -> Result<SessionState, ScrapeError> {
        let cookies = self
            .jar
            .snapshot(now_secs(&self.clock))
            .map_err(|why| ScrapeError::engine("the session's cookies", why))?;
        Ok(SessionState {
            cookies,
            ..SessionState::default()
        })
    }

    fn cookies_for(&self, url: &str) -> Result<Vec<(String, String)>, ScrapeError> {
        let unsaid = |why: String| ScrapeError::engine("the jar's cookies for an address", why);
        let uri = url
            .parse::<Uri>()
            .map_err(|e| unsaid(format!("the address {url} does not parse: {e}")))?;
        // As over HTTP/2: each cookie a value of its own.
        let values = match self.jar.cookies(&uri, Version::HTTP_2) {
            Cookies::Uncompressed(values) => values,
            Cookies::Empty => Vec::new(),
            _ => {
                return Err(unsaid(
                    "the jar joined its cookies, not one a value as over HTTP/2".into(),
                ));
            }
        };
        values
            .iter()
            .map(|value| {
                std::str::from_utf8(value.as_bytes())
                    .ok()
                    .and_then(|pair| pair.split_once('='))
                    .map(|(name, value)| (name.to_string(), value.to_string()))
                    .ok_or_else(|| {
                        unsaid(format!(
                            "a cookie the jar sends is no `name=value`: {value:?}"
                        ))
                    })
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/wreq/fetch/session.rs"]
mod tests;
