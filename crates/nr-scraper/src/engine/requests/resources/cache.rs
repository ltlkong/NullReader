//! RFC 9111 shared-cache rules for the store, via `http-cache-semantics` (the only place it is
//! named).

use std::time::{Duration, SystemTime};

use http::header::{
    ACCEPT_ENCODING, CONNECTION, CONTENT_ENCODING, CONTENT_LENGTH, COOKIE, HOST,
    PROXY_AUTHENTICATE, PROXY_AUTHORIZATION, SET_COOKIE, TE, TRAILER, TRANSFER_ENCODING, UPGRADE,
};
use http::{HeaderMap, HeaderName, Method, StatusCode};
use http_cache_semantics::{BeforeRequest, CacheOptions, CachePolicy};

/// A request as the cache rules read it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    /// As the page sent them.
    pub headers: &'a HeaderMap,
}

/// The response headers a stored response is never described by.
const RESPONSE_LEFT_OUT: [HeaderName; 12] = [
    SET_COOKIE,
    CONTENT_ENCODING,
    CONTENT_LENGTH,
    CONNECTION,
    TE,
    TRAILER,
    TRANSFER_ENCODING,
    UPGRADE,
    PROXY_AUTHENTICATE,
    PROXY_AUTHORIZATION,
    HeaderName::from_static("keep-alive"),
    HeaderName::from_static("proxy-connection"),
];

/// The request headers neither kept nor asked by.
const REQUEST_LEFT_OUT: [HeaderName; 3] = [COOKIE, HOST, ACCEPT_ENCODING];

/// `headers` less `left_out`.
fn less(headers: &HeaderMap, left_out: &[HeaderName]) -> HeaderMap {
    let mut kept = HeaderMap::with_capacity(headers.len());
    for (name, value) in headers {
        if !left_out.contains(name) {
            kept.append(name.clone(), value.clone());
        }
    }
    kept
}

/// A reply's headers as a stored copy of it is described and given again: never the cookies it
/// set, nor how it crossed the wire.
pub(crate) fn stored_headers(headers: &HeaderMap) -> HeaderMap {
    less(headers, &RESPONSE_LEFT_OUT)
}

/// The request as the package reads it; none for an address or method it cannot take.
fn request(asking: &Request<'_>) -> Option<http::request::Parts> {
    let method = Method::from_bytes(asking.method.as_bytes()).ok()?;
    let mut request = http::Request::builder()
        .method(method)
        .uri(asking.url)
        .body(())
        .ok()?
        .into_parts()
        .0;
    request.headers = less(asking.headers, &REQUEST_LEFT_OUT);
    Some(request)
}

/// Heuristic freshness: share of the `Last-Modified` age a response with no explicit lifetime stays
/// fresh.
const HEURISTIC: f32 = 0.1;

/// How one response may be cached, as it was described when it came.
#[derive(Debug, Clone)]
pub(crate) struct Policy(CachePolicy);

impl Policy {
    /// The response to `asking` with `status` and `headers` that came at `now`, as a shared cache
    /// reads it.
    pub(crate) fn of(
        asking: &Request<'_>,
        status: u16,
        headers: &HeaderMap,
        now: SystemTime,
    ) -> Option<Self> {
        Self::described(asking, status, headers, now, HEURISTIC)
    }

    /// The same response with no lifetime guessed from `Last-Modified`.
    pub(crate) fn named(
        asking: &Request<'_>,
        status: u16,
        headers: &HeaderMap,
        now: SystemTime,
    ) -> Option<Self> {
        Self::described(asking, status, headers, now, 0.0)
    }

    /// The response described with `heuristic` the share of the age its `Last-Modified` gives it
    /// that it is fresh for when it names none.
    fn described(
        asking: &Request<'_>,
        status: u16,
        headers: &HeaderMap,
        now: SystemTime,
        heuristic: f32,
    ) -> Option<Self> {
        let request = request(asking)?;
        let mut response = http::Response::builder()
            .status(StatusCode::from_u16(status).ok()?)
            .body(())
            .ok()?
            .into_parts()
            .0;
        response.headers = stored_headers(headers);
        let options = CacheOptions {
            shared: true,
            cache_heuristic: heuristic,
            immutable_min_time_to_live: Duration::ZERO,
            ignore_cargo_cult: false,
        };
        Some(Self(CachePolicy::new_options(
            &request, &response, now, options,
        )))
    }

    /// Whether a shared cache may store it.
    pub(crate) fn storable(&self) -> bool {
        self.0.is_storable()
    }

    /// Whether it is no longer fresh at `now`.
    pub(crate) fn is_stale(&self, now: SystemTime) -> bool {
        self.0.is_stale(now)
    }

    /// How long it is still fresh from `now` (never the time `stale-while-revalidate` grants past
    /// that).
    pub(crate) fn time_to_live(&self, now: SystemTime) -> Duration {
        self.0.time_to_live(now)
    }

    /// The headers to give `asking` with the stored body at `now`, when it may be given without
    /// asking the server.
    pub(crate) fn serves(&self, asking: &Request<'_>, now: SystemTime) -> Option<HeaderMap> {
        let request = request(asking)?;
        match self.0.before_request(&request, now) {
            BeforeRequest::Fresh(response) => {
                Some(less(&response.headers, &[CONTENT_ENCODING, CONTENT_LENGTH]))
            }
            BeforeRequest::Stale { .. } => None,
        }
    }

    /// As it is stored in a head; one that does not serialise is the error.
    pub(crate) fn to_json(&self) -> Result<serde_json::Value, String> {
        serde_json::to_value(&self.0)
            .map_err(|e| format!("the cache policy does not serialise: {e}"))
    }

    /// As a head stored it; what is no policy is the error, saying why.
    pub(crate) fn from_json(value: &serde_json::Value) -> Result<Self, String> {
        serde::Deserialize::deserialize(value)
            .map(Self)
            .map_err(|e| format!("the stored cache policy does not decode: {e}"))
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/engine/requests/resources/cache.rs"]
mod tests;
