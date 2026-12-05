//! wreq's errors -> transport failure kinds.

use nr_scraper::interfaces::client::{cause, kind_from_message, proxy_kind};
use nr_scraper::interfaces::{NetError, ScrapeError};
use nr_shared::error::chain;

/// What an HTTP/2 error says broke.
fn http2_kind(err: &http2::Error) -> Option<NetError> {
    if err.is_remote() {
        Some(NetError::Reset)
    } else if err.is_library() {
        Some(NetError::Protocol)
    } else {
        None
    }
}

pub(super) fn to_scrape_error(err: wreq::Error) -> ScrapeError {
    let message = chain(&err).to_string();
    let kind = if err.is_redirect() {
        NetError::Redirects
    } else if err.is_timeout() {
        NetError::Timeout
    } else if err.is_proxy_connect() {
        proxy_kind(&message)
    } else if err.is_dns() {
        NetError::Dns
    } else if err.is_tls() {
        NetError::Tls
    } else if let Some(kind) = cause::<http2::Error>(&err).and_then(http2_kind) {
        kind
    } else if err.is_connection_reset() {
        NetError::Reset
    } else if err.is_connect() {
        // A connect error: what its message says broke on the way, else the connection.
        match kind_from_message(&message) {
            NetError::Unknown => NetError::Connect,
            kind => kind,
        }
    } else if err.is_body() || err.is_decode() {
        NetError::Body
    } else if err.is_builder() {
        NetError::Request
    } else {
        kind_from_message(&message)
    };
    ScrapeError::network(kind, message)
}

#[cfg(test)]
#[path = "../../../tests/unit/wreq/fetch/errors.rs"]
mod tests;
