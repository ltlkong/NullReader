//! What every HTTP client's adaptor does the same way, whichever client it
//! is ([`crate::interfaces::tool::HttpClient`]):
//!
//! * what an error says of the transport's failure: the types it came from
//!   ([`cause`]), else its message
//! * what a proxy's answer to a tunnel's `CONNECT` that did not open it says
//!   broke ([`tunnel_answer`]): the one reading of it, the heavy engine's
//!   forwarder's too
//! * [`MOST_REDIRECTS`]: how many redirects a client follows, as far as a
//!   browser follows them (the judge's one number)

use std::error::Error;

use crate::interfaces::NetError;
pub use crate::judge::MOST_REDIRECTS;

/// The first error of `err`'s chain, `err` itself and then each source it came from, that is a `T`.
pub fn cause<'e, T: Error + 'static>(err: &'e (dyn Error + 'static)) -> Option<&'e T> {
    let mut next = Some(err);
    while let Some(err) = next {
        if let Some(found) = err.downcast_ref::<T>() {
            return Some(found);
        }
        next = err.source();
    }
    None
}

/// What a proxy's answer to a tunnel's `CONNECT` that did not open the tunnel says broke, by the
/// status it answered with (`None`: no status was heard, as a browser's own tunnel failure tells
/// none). Only the proxy's own refusal of the destination, its provider's rule for the site, is
/// [`NetError::ProxyConnect`] (2026-12-07):
///
/// * `407`: the proxy refused its credentials ([`NetError::ProxyUnavailable`]);
/// * `403`, or a redirect: the proxy refused the destination ([`NetError::ProxyConnect`]);
/// * a server error (a gateway's `502`, `503` or `504` among them): the proxy gave the tunnel up,
///   the destination not reached, the step held up at its exit ([`NetError::TunnelGaveUp`];
///   2026-12-07: some proxies answered `500` after holding `CONNECT` 10 s);
/// * any other status, or none heard: the proxy did not reach the destination
///   ([`NetError::Connect`]).
pub fn tunnel_answer(status: Option<u16>) -> NetError {
    match status {
        Some(407) => NetError::ProxyUnavailable,
        Some(403 | 300..=399) => NetError::ProxyConnect,
        Some(500..=599) => NetError::TunnelGaveUp,
        Some(_) | None => NetError::Connect,
    }
}

/// A failure at the proxy, as the client tells it in words. A SOCKS proxy's answer is read as an
/// HTTP proxy's status is ([`tunnel_answer`]): only its refusal by its own rules is the proxy
/// refusing the destination.
pub fn proxy_kind(message: &str) -> NetError {
    const UNUSABLE: [&str; 9] = [
        "failed to create underlying connection",
        "proxy connect error",
        "proxy authorization required",
        "invalid proxy response",
        "io error establishing tunnel",
        "tunnel error: unexpected end of file",
        "proxy server unreachable",
        "auth failure",
        "no acceptable auth methods",
    ];

    const REFUSED: [&str; 1] = ["connection not allowed by ruleset"];

    const UNREACHED: [&str; 5] = [
        "general socks server failure",
        "network unreachable",
        "host unreachable",
        "ttl expired",
        "error during socks handshake: connection refused",
    ];

    let m = message.to_ascii_lowercase();
    if m.contains("failed to resolve dns for socks target")
        || m.contains("could not resolve to acceptable address type")
    {
        NetError::Dns
    } else if REFUSED.iter().any(|r| m.contains(r)) {
        NetError::ProxyConnect
    } else if UNREACHED.iter().any(|u| m.contains(u)) {
        NetError::Connect
    } else if m.contains("tunnel error: unsuccessful") {
        // A tunnel the proxy did not open, its status not told.
        tunnel_answer(None)
    } else if UNUSABLE.iter().any(|u| m.contains(u))
        || m.contains("io error during socks handshake")
    {
        NetError::ProxyUnavailable
    } else {
        NetError::Unknown
    }
}

/// What a message says broke, where the client's typed errors do not say.
pub fn kind_from_message(message: &str) -> NetError {
    let m = message.to_ascii_lowercase();
    if m.contains("dns")
        || m.contains("resolve")
        || m.contains("lookup")
        || m.contains("name or service")
    {
        NetError::Dns
    } else if m.contains("proxy") || m.contains("tunnel") || m.contains("socks") {
        proxy_kind(message)
    } else if m.contains("tls")
        || m.contains("ssl")
        || m.contains("certificate")
        || m.contains("handshake")
    {
        NetError::Tls
    } else if m.contains("timed out") || m.contains("timeout") {
        NetError::Timeout
    } else if m.contains("reset") || m.contains("broken pipe") || m.contains("connection closed") {
        NetError::Reset
    } else if m.contains("connection refused")
        || m.contains("network is unreachable")
        || m.contains("no route to host")
        || m.contains("host is unreachable")
    {
        NetError::Connect
    } else {
        NetError::Unknown
    }
}

#[cfg(test)]
#[path = "../../tests/unit/interfaces/client.rs"]
mod tests;
