//! The store's rules as pure functions of request, response and stored state, plus their numbers.

use std::time::{Duration, SystemTime};

use http::HeaderMap;
use http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, CONTENT_TYPE, ORIGIN, RANGE, SET_COOKIE, VARY};
use nr_shared::resources::Head;
use url::Url;

use super::cache::{Policy, Request};
use crate::judge::Ended;

/// The most bytes of one body kept.
pub(crate) const MOST_BODY_BYTES: usize = 10_000_000;
/// How many contexts must have brought the very same body before it is given to another.
pub(crate) const AGREEING_CONTEXTS: usize = 2;
/// A request sent with cookies is kept only when its response is every visitor's alike.
const EVERY_VISITOR_FRESH: Duration = Duration::from_hours(24);

/// The request headers a browser itself sets on a script, style sheet or font it fetches.
const BROWSER_HEADERS: [&str; 20] = [
    "accept",
    "accept-encoding",
    "accept-language",
    "cache-control",
    "connection",
    "cookie",
    "dnt",
    "host",
    "if-modified-since",
    "if-none-match",
    "origin",
    "pragma",
    "priority",
    "purpose",
    "referer",
    "service-worker",
    "sec-gpc",
    "sec-purpose",
    "user-agent",
    "x-client-data",
];
/// The browser's own headers named by how they start (every longer one).
const BROWSER_HEADER_PREFIXES: [&str; 3] = ["sec-ch-", "sec-fetch-", "x-browser-"];

/// Whether a request header is one a browser itself sets on a script, style sheet or font.
fn is_browser_header(name: &str) -> bool {
    BROWSER_HEADERS.contains(&name)
        || BROWSER_HEADER_PREFIXES
            .iter()
            .any(|prefix| name.len() > prefix.len() && name.starts_with(prefix))
}

/// Whether a request may be given from the store and what it brings kept.
pub(crate) fn shareable(method: &str, headers: &HeaderMap) -> bool {
    method == "GET"
        && !headers.contains_key(RANGE)
        && headers.keys().all(|name| is_browser_header(name.as_str()))
}

/// The cookies sent with an address, to tell whether they changed.
pub(crate) fn cookie_state(cookies: &[(String, String)]) -> String {
    let mut pairs: Vec<String> = cookies
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    pairs.sort_unstable();
    pairs.join("; ")
}

/// A response the store keeps.
#[derive(Debug, Clone)]
pub(crate) struct Keeping {
    pub policy: Policy,
    pub every_visitor_alike: bool,
}

/// Whether `ended` answered `request` at its own address.
fn not_redirected(request: &Request<'_>, ended: &Ended) -> bool {
    let Some(from) = ended.from.as_deref() else {
        return true;
    };
    let address = |url: &str| {
        Url::parse(url).ok().map(|mut url| {
            url.set_fragment(None);
            url
        })
    };
    address(from).is_some() && address(from) == address(request.url)
}

/// Whether the server says its response depends on the request's cookies.
fn varies_by_cookie(headers: &HeaderMap) -> bool {
    headers
        .get_all(VARY)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|name| name.trim().eq_ignore_ascii_case("cookie"))
}

/// Whether the response lets the request's origin read it, as the browser checks it.
pub(crate) fn allows_origin(response: &HeaderMap, request: &Request<'_>) -> bool {
    let Some(origin) = request
        .headers
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok())
    else {
        return true;
    };
    let own = Url::parse(request.url).is_ok_and(|url| url.origin().ascii_serialization() == origin);
    if own {
        return true;
    }
    let allowed = response
        .get(ACCESS_CONTROL_ALLOW_ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::trim);
    allowed == Some("*") || allowed == Some(origin)
}

/// Whether a body of this content type comes from the tool as its bytes.
fn is_utf8_or_bytes(headers: &HeaderMap) -> bool {
    let Some(value) = headers.get(CONTENT_TYPE) else {
        return true;
    };
    let Some(mime) = value.to_str().ok().and_then(crate::content::mime_of) else {
        return false;
    };
    mime.get_param(mime::CHARSET).is_none_or(|charset| {
        let charset = charset.as_str();
        charset.eq_ignore_ascii_case("utf-8") || charset.eq_ignore_ascii_case("utf8")
    })
}

/// Whether the response to `request` is the same file for every visitor.
pub(crate) fn every_visitor_alike(
    request: &Request<'_>,
    response: &HeaderMap,
    hashed: bool,
    now: SystemTime,
) -> bool {
    let Some(named) = Policy::named(request, 200, response, now) else {
        return false;
    };
    named.time_to_live(now) >= EVERY_VISITOR_FRESH || (hashed && !named.is_stale(now))
}

/// How the store keeps what `ended` brought `request`, when it may.
pub(crate) fn keeping(
    request: &Request<'_>,
    ended: &Ended,
    with_cookies: bool,
    hashed: bool,
    now: SystemTime,
) -> Option<Keeping> {
    let headers = &ended.headers;
    if ended.status != Some(200)
        || !not_redirected(request, ended)
        || headers.contains_key(SET_COOKIE)
        || varies_by_cookie(headers)
        || !allows_origin(headers, request)
        || !is_utf8_or_bytes(headers)
    {
        return None;
    }
    let policy = Policy::of(request, 200, headers, now)?;
    if !policy.storable() || policy.is_stale(now) {
        return None;
    }
    let every_visitor_alike = every_visitor_alike(request, headers, hashed, now);
    (!with_cookies || every_visitor_alike).then_some(Keeping {
        policy,
        every_visitor_alike,
    })
}

/// Whether a body that came is kept.
pub(crate) fn keeps_body(body: &[u8], vendor_script: bool) -> bool {
    !vendor_script && body.len() <= MOST_BODY_BYTES
}

/// Whether enough contexts brought the stored body for it to be given to another: no one visitor's.
pub(crate) fn agreed(head: &Head) -> bool {
    head.brought_by.len() >= AGREEING_CONTEXTS
}

/// The headers to give `request` the stored body with, by `head` and its `policy`.
pub(crate) fn serves(
    head: &Head,
    policy: &Policy,
    request: &Request<'_>,
    now: SystemTime,
) -> Option<HeaderMap> {
    if !agreed(head) {
        return None;
    }
    policy.serves(request, now)
}

/// Whether the store wants what `context` brings for a request it gives nothing to.
pub(crate) fn wants_bringing(head: Option<&Head>, context: &str) -> bool {
    match head {
        None => true,
        Some(head) => !agreed(head) && !head.brought_by.iter().any(|c| c == context),
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/engine/requests/resources/rules.rs"]
mod tests;
