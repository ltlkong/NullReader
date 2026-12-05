//! A heavy browser's navigation.

use std::time::Duration;

use cdp_pilot::{Commit, Navigation, Page};
use nr_shared::model::{Failure, FailureReason};
use tokio::time::Instant;

use crate::engine::live::DocumentResponse;
use crate::interfaces::{NetError, ScrapeError};
use crate::net::forward::Forwarded;

/// Maps the browser's `net::ERR_*` navigation errors to transport failure kinds.
pub(crate) fn net_error(text: &str) -> ScrapeError {
    let code = text.trim();
    let kind = if code.contains("NAME_NOT_RESOLVED") || code.contains("NAME_RESOLUTION_FAILED") {
        NetError::Dns
    } else if code.contains("TUNNEL_CONNECTION_FAILED")
        || code.contains("SOCKS_CONNECTION_HOST_UNREACHABLE")
    {
        NetError::ProxyConnect
    } else if code.contains("PROXY") || code.contains("SOCKS") {
        NetError::ProxyUnavailable
    } else if code.contains("SSL") || code.contains("CERT") {
        NetError::Tls
    } else if code.contains("TIMED_OUT") {
        NetError::Timeout
    } else if code.contains("CONNECTION_RESET")
        || code.contains("CONNECTION_CLOSED")
        || code.contains("EMPTY_RESPONSE")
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
        return Failure::new(FailureReason::Engine, code).into();
    } else if code.contains("INVALID_HTTP_RESPONSE")
        || code.contains("INVALID_CHUNKED_ENCODING")
        || code.contains("CONTENT_LENGTH_MISMATCH")
        || code.contains("INCOMPLETE_CHUNKED_ENCODING")
        || code.contains("RESPONSE_HEADERS_MULTIPLE")
        || code.contains("RESPONSE_HEADERS_TOO_BIG")
        || code.contains("CONTENT_DECODING_FAILED")
        || code.contains("HTTP2_PROTOCOL_ERROR")
        || code.contains("QUIC_PROTOCOL_ERROR")
    {
        NetError::Protocol
    } else {
        NetError::Unknown
    };
    ScrapeError::network(kind, code)
}

/// A navigation's failure: what the browser said of it, a timeout, or the engine's.
fn cdp_error(err: cdp_pilot::Error) -> ScrapeError {
    match err {
        cdp_pilot::Error::Message(text) => net_error(&text),
        cdp_pilot::Error::Timeout => {
            ScrapeError::network(NetError::Timeout, "navigation timed out")
        }
        other => Failure::new(FailureReason::Engine, format!("cdp: {other}")).into(),
    }
}

/// Navigate and return at the main frame's commit, the navigation going on in the returned
/// [`Navigation`].
pub(crate) async fn goto(
    page: &Page,
    url: &str,
    timeout: Duration,
    forwarded: Option<&Forwarded>,
) -> Result<Navigation, ScrapeError> {
    let started = Instant::now();
    let committed = tokio::time::timeout(timeout, async {
        let mut navigation = page.goto(url).await?;
        if navigation.commit() == Commit::ErrorPage {
            navigation.loaded().await?;
        }
        Ok::<_, cdp_pilot::Error>(navigation)
    })
    .await;
    let err = match committed {
        Ok(Ok(navigation)) => {
            tracing::debug!(
                committed_ms = started.elapsed().as_millis() as u64,
                "committed"
            );
            return Ok(navigation);
        }
        Ok(Err(err)) => cdp_error(err),
        Err(_) => ScrapeError::network(NetError::Timeout, "navigation timed out"),
    };
    Err(forwarded
        .and_then(|f| f.failure_for(url, started))
        .unwrap_or(err))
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
