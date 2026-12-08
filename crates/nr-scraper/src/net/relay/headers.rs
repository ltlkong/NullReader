//! Headers on their way between a rendered page and the HTTP session.

use http::header::{
    CONNECTION, CONTENT_ENCODING, CONTENT_LENGTH, COOKIE, HOST, PROXY_AUTHORIZATION, TE, TRAILER,
    TRANSFER_ENCODING, UPGRADE,
};
use http::{HeaderMap, HeaderName};

use crate::interfaces::tool::is_client_header;

/// Hop-by-hop headers: they describe one connection (renderer to relay, or client to site) and are
/// never passed on.
fn is_hop_header(name: &HeaderName) -> bool {
    [
        CONNECTION,
        TE,
        TRAILER,
        TRANSFER_ENCODING,
        UPGRADE,
        PROXY_AUTHORIZATION,
    ]
    .contains(name)
        || matches!(name.as_str(), "keep-alive" | "proxy-connection")
}

/// A page's header the HTTP session writes itself.
fn is_session_header(name: &HeaderName) -> bool {
    is_client_header(name) || is_hop_header(name) || [HOST, CONTENT_LENGTH, COOKIE].contains(name)
}

/// The page's headers as the session sends them: without the session's own.
pub(super) fn request_headers(page: &HeaderMap) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in page {
        if !is_session_header(name) {
            headers.append(name.clone(), value.clone());
        }
    }
    headers
}

/// The cookie pairs of the page's `Cookie` header(s).
pub(super) fn page_cookies(page: &HeaderMap) -> Vec<(String, String)> {
    page.get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            let name = name.trim();
            (!name.is_empty()).then(|| (name.to_string(), value.trim().to_string()))
        })
        .collect()
}

/// A response's headers as the page is given them: the body comes decoded, so its wire headers no
/// longer apply. Its cookies go to the page too, as a browser's replies set them, so the page's
/// scripts read them (`document.cookie`); the session's jar keeps them as well and decides what
/// each request sends.
pub(crate) fn response_headers(headers: &HeaderMap) -> HeaderMap {
    let mut out = HeaderMap::new();
    for (name, value) in headers {
        if !is_hop_header(name) && ![CONTENT_ENCODING, CONTENT_LENGTH].contains(name) {
            out.append(name.clone(), value.clone());
        }
    }
    out
}

#[cfg(test)]
#[path = "../../../tests/unit/net/relay/headers.rs"]
mod tests;
