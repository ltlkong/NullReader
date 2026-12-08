//! The relay: every request of a rendered page goes out through the step's HTTP session.
//!
//! The site sees one client (fingerprint, proxy, cookies) and the renderer never touches the
//! network. Each request is first asked of the request policy: refused (`403`/`502`, not counted as
//! activity), held (a list's next part: sent once an act of the request's own lets it go, else
//! never answered during the render), given in the network's place (from the store, or a style
//! sheet the document already loaded), or sent. The first GET of the document URL is answered with
//! the document already downloaded, never fetched twice.
//!
//! Before the page is read its relay is cut ([`OpenRelay::cut`]): what is on its way fails, and
//! what the page asks until the read is answered is held before it is asked of the policy, neither
//! sent nor answered, so the page is read as it stands. It goes as a request asked then once the
//! page goes on after its read ([`OpenRelay::go_on`]); a page closed after its read lets it go
//! nowhere.

mod ca;
mod handled;
mod headers;
mod proxy;

use crate::judge::RequestKind;
use bytes::Bytes;
use http::header::{ACCEPT, UPGRADE};
use http::{HeaderMap, Method};
use nr_shared::site::request_address;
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
/// the first type `Accept` names (an image's, a style sheet's, a document's, as a browser's request
/// for one names it first) and the address's extension; every request but a frame's document
/// counts as the main frame's.
///
/// The renderers send `Sec-Fetch-Dest` to a secure (`https`) address alone, as a browser does
/// (each light renderer measured, 2026-12-08; see `scrapers.md`): every script's load (`script`, a
/// module's and one a script adds too), every style sheet's (`style`), every data request's
/// (`empty`). To an `http` address a script's load and a data request carry the same headers in
/// the same order, so a script whose address names no extension is told data there.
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
    let first = first_accepted(headers);
    match first.as_deref() {
        Some(first) if first.starts_with("image/") => return (RequestKind::Image, true),
        Some("text/css") => return (RequestKind::Style, true),
        _ => {}
    }
    if let Some(kind) = RequestKind::by_extension(url) {
        return (kind, true);
    }
    if first.as_deref() == Some("text/html") {
        (RequestKind::Document, true)
    } else {
        (RequestKind::Data, true)
    }
}

/// The first media type a request's `Accept` names, in lower case, without its parameters.
fn first_accepted(headers: &HeaderMap) -> Option<String> {
    let accept = headers.get(ACCEPT)?.to_str().ok()?;
    let first = accept.split(',').next()?.split(';').next()?.trim();
    (!first.is_empty()).then(|| first.to_ascii_lowercase())
}

/// The renderer loading the document's own address.
fn is_document(method: &Method, url: &Url, document: &Url) -> bool {
    *method == Method::GET && request_address(url.clone()) == *document
}

/// A CA for this crate's tests.
#[cfg(test)]
#[path = "../../../tests/support/net/relay/ca.rs"]
pub(crate) mod made_ca;
#[cfg(test)]
#[path = "../../../tests/unit/net/relay/mod.rs"]
mod tests;
