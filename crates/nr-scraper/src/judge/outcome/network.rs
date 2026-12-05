//! A transport failure: the tool says what broke ([`NetError`]), and what that is (its reason) is
//! decided here, because it depends on what was in play.

use nr_shared::model::{Failure, FailureReason, WaitedOn};

use super::Attempt;

/// What broke below the reply, as the tool that saw it reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetError {
    /// The exchange timed out.
    Timeout,
    /// The host's name could not be resolved.
    Dns,
    /// TCP connect to the origin failed.
    Connect,
    /// The proxy itself could not be used.
    ProxyUnavailable,
    /// The proxy answered but did not open the tunnel to this destination.
    ProxyConnect,
    /// TLS failed: its handshake, or the certificate.
    Tls,
    /// Connection reset or closed mid-exchange.
    Reset,
    /// Reading or decoding the response body failed.
    Body,
    /// The peer spoke invalid HTTP.
    Protocol,
    /// The site redirected more often than is followed.
    Redirects,
    /// The site asked for credentials nothing answers (a `401` challenge a navigation fails on).
    Credentials,
    /// No request can be made of what was asked (its address builds none).
    Request,
    /// What the tool said tells none of these: its message is reported as it said it.
    Unknown,
}

/// The failure a transport failure is.
pub fn network(kind: NetError, message: &str, at: Attempt) -> Failure {
    let reason = match kind {
        NetError::ProxyUnavailable => FailureReason::ProxyUnavailable,
        NetError::ProxyConnect => FailureReason::ProxyConnect,
        NetError::Dns if at.used_proxy => FailureReason::ExitDns,
        NetError::Dns => FailureReason::NoSuchHost,
        NetError::Connect | NetError::Reset | NetError::Body => FailureReason::Connect,
        // The handshake is end to end with the origin even through a tunnel;
        // origins that reject a TLS fingerprint fail exactly here.
        NetError::Tls => FailureReason::Tls,
        // No client bounds an exchange but by the step's time.
        NetError::Timeout => FailureReason::Timeout,
        NetError::Protocol | NetError::Unknown => FailureReason::Engine,
        // The site's answer, as a status that is no page would be.
        NetError::Redirects | NetError::Credentials => FailureReason::HttpStatus,
        NetError::Request => FailureReason::BadAddress,
    };
    let failure = Failure::new(reason, message);
    match reason {
        FailureReason::Timeout => failure.waiting_on(WaitedOn::Site),
        _ => failure,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/outcome/network.rs"]
mod tests;
