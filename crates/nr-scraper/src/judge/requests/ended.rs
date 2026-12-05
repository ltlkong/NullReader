//! How a live page's request ended, as the tool that runs the page tells it.

use bytes::Bytes;
use http::HeaderMap;

/// How a request ended, as the tool that runs the page tells it.
#[derive(Debug, Clone, Default)]
pub struct Ended {
    /// The status it was answered with; `None`: it failed.
    pub status: Option<u16>,
    /// It failed because the connection was reset or closed under it.
    pub reset: bool,
    /// The reply's headers, as far as the tool tells them.
    pub headers: HeaderMap,
    /// The address the reply came from, when the tool followed redirects itself (a relay's client
    /// does).
    pub from: Option<String>,
    /// The reply's body, when the tool holds it as the request ends (a relay does).
    pub body: Option<Bytes>,
}

impl Ended {
    /// Answered with `status`, nothing more told.
    pub fn answered(status: u16) -> Self {
        Self {
            status: Some(status),
            ..Self::default()
        }
    }

    /// Failed; `reset`: the connection was reset or closed under it.
    pub fn failed(reset: bool) -> Self {
        Self {
            reset,
            ..Self::default()
        }
    }
}
