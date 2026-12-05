//! The relay: every request of a rendered page goes out through the step's HTTP session.
//!
//! The site sees one client (fingerprint, proxy, cookies) and the renderer never touches the
//! network. Each request is first asked of the request policy: refused (`403`/`502`, not counted as
//! activity), held (never answered during the render), served from the store, or sent. The first GET
//! of the document URL is answered with the document already downloaded, never fetched twice.

mod ca;
mod handled;
mod headers;
mod proxy;

use crate::judge::RequestKind;
use bytes::Bytes;
use http::header::{ACCEPT, UPGRADE};
use http::{HeaderMap, Method};
use url::Url;

pub(crate) use self::ca::Relay;
pub use self::ca::RelayConfig;
pub(crate) use self::headers::response_headers;
pub(crate) use self::proxy::OpenRelay;

/// The document the HTTP client already downloaded. The page starts from it; it is never fetched
/// again.
pub(crate) struct Document {
    /// URL after redirects.
    pub url: Url,
    pub status: http::StatusCode,
    /// As the page is to be given them (`response_headers`).
    pub headers: HeaderMap,
    /// The whole body, decoded.
    pub body: Bytes,
}

/// What a request is for, and whether it is asked by the page's main frame.
///
/// A proxy cannot see the renderer's resource types, so this goes by the upgrade, `Sec-Fetch-Dest`,
/// `Accept` and the address's extension; every request but a frame's document counts as the main frame's.
pub(crate) fn kind_of(url: &Url, headers: &HeaderMap) -> (RequestKind, bool) {
    if headers.contains_key(UPGRADE) {
        return (RequestKind::Socket, true);
    }
    if let Some(dest) = headers.get("sec-fetch-dest").and_then(|v| v.to_str().ok()) {
        let kind = match dest.trim().to_ascii_lowercase().as_str() {
            "script" | "worker" | "sharedworker" | "serviceworker" | "audioworklet"
            | "paintworklet" => RequestKind::Script,
            "style" => RequestKind::Style,
            "empty" => RequestKind::Data,
            "document" => RequestKind::Document,
            "iframe" | "frame" | "embed" | "object" | "fencedframe" => {
                return (RequestKind::Document, false);
            }
            "image" => RequestKind::Image,
            "audio" | "video" => RequestKind::Media,
            "track" => RequestKind::TextTrack,
            "font" => RequestKind::Font,
            "manifest" => RequestKind::Manifest,
            "report" => RequestKind::Ping,
            _ => RequestKind::Other,
        };
        return (kind, true);
    }
    let accept = headers.get(ACCEPT).and_then(|v| v.to_str().ok());
    if accept.is_some_and(|a| {
        a.split(',')
            .next()
            .is_some_and(|first| first.trim().to_ascii_lowercase().starts_with("image/"))
    }) {
        return (RequestKind::Image, true);
    }
    if let Some(kind) = RequestKind::by_extension(url) {
        return (kind, true);
    }
    if accept.is_some_and(|a| a.trim_start().to_ascii_lowercase().starts_with("text/html")) {
        (RequestKind::Document, true)
    } else {
        (RequestKind::Data, true)
    }
}

/// The renderer loading the document's own address.
fn is_document(method: &Method, url: &Url, document: &Url) -> bool {
    let mut url = url.clone();
    url.set_fragment(None);
    *method == Method::GET && url == *document
}

/// A CA for this crate's tests.
#[cfg(test)]
#[path = "../../../tests/support/net/relay/ca.rs"]
pub(crate) mod made_ca;
#[cfg(test)]
#[path = "../../../tests/unit/net/relay/mod.rs"]
mod tests;
