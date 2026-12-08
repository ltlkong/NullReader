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
    /// TCP connect to the origin failed, or the proxy did not reach it (a tunnel it did not open for
    /// another reason than its own refusal: [`crate::interfaces::client::tunnel_answer`]).
    Connect,
    /// The proxy itself could not be used.
    ProxyUnavailable,
    /// The proxy refused, by its own word, to open the tunnel to this destination: its provider's
    /// rule for the site ([`crate::interfaces::client::tunnel_answer`]).
    ProxyConnect,
    /// The proxy gave the tunnel up with its own server error: the destination not reached, the
    /// step held up at its exit ([`crate::interfaces::client::tunnel_answer`]).
    TunnelGaveUp,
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
    /// A request that may go out only on a connection already open found none: the proxy or the
    /// site closed the one kept, and nothing was sent
    /// ([`crate::interfaces::tool::HttpRequest::kept_only`]).
    NotKept,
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
        NetError::Connect | NetError::TunnelGaveUp | NetError::Reset | NetError::Body => {
            FailureReason::Connect
        }
        // The handshake is end to end with the origin even through a tunnel;
        // origins that reject a TLS fingerprint fail exactly here.
        NetError::Tls => FailureReason::Tls,
        // No client bounds an exchange but by the step's time.
        NetError::Timeout => FailureReason::Timeout,
        NetError::Protocol | NetError::Unknown => FailureReason::Engine,
        // The site's answer, as a status that is no page would be.
        NetError::Redirects | NetError::Credentials => FailureReason::HttpStatus,
        NetError::Request => FailureReason::BadAddress,
        // A warm route's kept connection is gone: never run on a new one in its place.
        NetError::NotKept => FailureReason::NoParkedPage,
    };
    let failure = Failure::new(reason, message);
    match (kind, reason) {
        (NetError::TunnelGaveUp, _) => failure.waiting_on(WaitedOn::Exit),
        (_, FailureReason::Timeout) => failure.waiting_on(WaitedOn::Site),
        _ => failure,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/outcome/network.rs"]
mod tests;
