//! An HTTP client's errors -> transport failure kinds.

use std::error::Error;

use crate::interfaces::NetError;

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

/// A failure at the proxy, as the client tells it.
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

    const REFUSED: [&str; 7] = [
        "tunnel error: unsuccessful",
        "general socks server failure",
        "connection not allowed by ruleset",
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
#[path = "../../../tests/unit/interfaces/client/errors.rs"]
mod tests;
