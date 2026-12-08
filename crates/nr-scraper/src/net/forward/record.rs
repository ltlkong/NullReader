use std::collections::VecDeque;
use std::sync::Mutex;

use tokio::time::Instant;

use crate::interfaces::client::tunnel_answer;
use crate::interfaces::{NetError, ScrapeError};

/// Failures a forwarder keeps, the newest last: enough for the requests a navigation makes at once.
const KEPT: usize = 256;

/// What went wrong at the upstream proxy for one request through a forwarder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UpstreamFailure {
    /// No connection to the upstream.
    Unreachable,
    /// The upstream rejected the credentials (`407`).
    CredentialsRejected,
    /// Connected, but the upstream did not answer within the answer time, or closed the connection
    /// or answered something that is not HTTP.
    NoAnswer,
    /// The upstream answered the `CONNECT` with this status: it did not open the tunnel to the
    /// target.
    Answered(u16),
}

impl UpstreamFailure {
    /// The navigation error this failure is.
    pub(super) fn into_error(self, target: &str) -> ScrapeError {
        match self {
            UpstreamFailure::Unreachable => {
                ScrapeError::network(NetError::ProxyUnavailable, "proxy unreachable")
            }
            UpstreamFailure::CredentialsRejected => ScrapeError::network(
                NetError::ProxyUnavailable,
                "proxy rejected its credentials (407)",
            ),
            UpstreamFailure::NoAnswer => {
                ScrapeError::network(NetError::ProxyUnavailable, "proxy did not answer")
            }
            // Its own refusal of the target, or the target not reached: by its status.
            UpstreamFailure::Answered(status) => ScrapeError::network(
                tunnel_answer(Some(status)),
                format!("proxy did not open the tunnel to {target} ({status})"),
            ),
        }
    }
}

struct Recorded {
    at: Instant,
    /// `host:port` the request was for.
    target: String,
    failure: UpstreamFailure,
}

#[derive(Default)]
pub(super) struct Failures {
    log: Mutex<VecDeque<Recorded>>,
}

impl Failures {
    pub(super) fn record(&self, target: &str, failure: UpstreamFailure) {
        let mut log = self.log.lock().expect("log lock");
        if log.len() == KEPT {
            log.pop_front();
        }
        log.push_back(Recorded {
            at: Instant::now(),
            target: target.to_ascii_lowercase(),
            failure,
        });
    }

    /// The newest failure for `target` (`host:port`) at or after `since`.
    pub(super) fn latest(&self, target: &str, since: Instant) -> Option<UpstreamFailure> {
        let log = self.log.lock().expect("log lock");
        log.iter()
            .rev()
            .take_while(|r| r.at >= since)
            .find(|r| r.target.eq_ignore_ascii_case(target))
            .map(|r| r.failure)
    }
}
