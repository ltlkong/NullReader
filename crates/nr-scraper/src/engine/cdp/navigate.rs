//! What a heavy browser's navigation failing is, by what the browser said.

use nr_shared::model::{Failure, FailureReason};

use crate::engine::live::DocumentResponse;
use crate::interfaces::client::tunnel_answer;
use crate::interfaces::{NetError, ScrapeError};

/// What broke, by the browser's own `net::ERR_*` error text: the one reading of it, for a
/// navigation's failure and a request's alike. None: the browser gave the request up itself (a
/// client blocked it, or it was aborted). A reset HTTP/2 stream is a reset: the browser tells one as
/// `HTTP2_PROTOCOL_ERROR`, which only the site sends.
pub(crate) fn net_kind(text: &str) -> Option<NetError> {
    let code = text.trim();
    Some(
        if code.contains("NAME_NOT_RESOLVED") || code.contains("NAME_RESOLUTION_FAILED") {
            NetError::Dns
        } else if code.contains("TUNNEL_CONNECTION_FAILED") {
            // The browser does not tell the status its proxy answered: none heard. A forwarder's
            // record of it is read before this (`Forwarded::failure_for`).
            tunnel_answer(None)
        } else if code.contains("SOCKS_CONNECTION_HOST_UNREACHABLE") {
            // The SOCKS proxy did not reach the host: no refusal of its own.
            NetError::Connect
        } else if code.contains("PROXY") || code.contains("SOCKS") {
            NetError::ProxyUnavailable
        } else if code.contains("SSL") || code.contains("CERT") {
            NetError::Tls
        } else if code.contains("TIMED_OUT") {
            NetError::Timeout
        } else if code.contains("CONNECTION_RESET")
            || code.contains("CONNECTION_CLOSED")
            || code.contains("EMPTY_RESPONSE")
            || code.contains("HTTP2_PROTOCOL_ERROR")
        {
            NetError::Reset
        } else if code.contains("ERR_CONNECTION")
            || code.contains("ADDRESS_UNREACHABLE")
            || code.contains("INTERNET_DISCONNECTED")
        {
            NetError::Connect
        } else if code.contains("TOO_MANY_REDIRECTS") {
            NetError::Redirects
        } else if code.contains("ERR_INVALID_AUTH_CREDENTIALS") {
            NetError::Credentials
        } else if code.contains("BLOCKED_BY_CLIENT") || code.contains("ABORTED") {
            return None;
        } else if code.contains("INVALID_HTTP_RESPONSE")
            || code.contains("INVALID_CHUNKED_ENCODING")
            || code.contains("CONTENT_LENGTH_MISMATCH")
            || code.contains("INCOMPLETE_CHUNKED_ENCODING")
            || code.contains("RESPONSE_HEADERS_MULTIPLE")
            || code.contains("RESPONSE_HEADERS_TOO_BIG")
            || code.contains("CONTENT_DECODING_FAILED")
            || code.contains("QUIC_PROTOCOL_ERROR")
        {
            NetError::Protocol
        } else {
            NetError::Unknown
        },
    )
}

/// Whether a navigation's failure is the browser giving it up itself (`net::ERR_ABORTED`): what
/// ends the navigation to a reply the browser downloads rather than shows, once its reply was
/// recorded.
pub(crate) fn aborted(err: &ScrapeError) -> bool {
    matches!(err, ScrapeError::Failed(failure)
        if failure.reason == FailureReason::Engine && failure.message.contains("ERR_ABORTED"))
}

/// A navigation's failure, by the browser's `net::ERR_*` error text ([`net_kind`]): a transport
/// failure, or the engine's when the browser gave the navigation up itself.
pub(crate) fn net_error(text: &str) -> ScrapeError {
    let code = text.trim();
    match net_kind(code) {
        Some(kind) => ScrapeError::network(kind, code),
        None => Failure::new(FailureReason::Engine, code).into(),
    }
}

/// A browser's navigation's failure: what the browser said of it, a timeout, or the engine's.
pub(crate) fn cdp_error(err: cdp_pilot::Error) -> ScrapeError {
    match err {
        cdp_pilot::Error::Message(text) => net_error(&text),
        cdp_pilot::Error::Timeout => {
            ScrapeError::network(NetError::Timeout, "navigation timed out")
        }
        other => Failure::new(FailureReason::Engine, format!("cdp: {other}")).into(),
    }
}

/// The package's document response as the engine's.
pub(crate) fn document_response(response: cdp_pilot::Response) -> DocumentResponse {
    DocumentResponse {
        status: response.status,
        headers: response.headers,
        url: response.url,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/cdp/navigate.rs"]
mod tests;
