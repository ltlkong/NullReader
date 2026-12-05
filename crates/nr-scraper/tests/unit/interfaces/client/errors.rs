use super::*;

#[test]
fn what_a_message_says_broke() {
    assert_eq!(
        kind_from_message("dns error: failed to lookup address"),
        NetError::Dns
    );
    assert_eq!(
        kind_from_message("tunnel error: unsuccessful"),
        NetError::ProxyConnect
    );
    assert_eq!(
        kind_from_message("TLS handshake failed: SSLV3_ALERT_HANDSHAKE_FAILURE"),
        NetError::Tls
    );
    assert_eq!(kind_from_message("operation timed out"), NetError::Timeout);
    assert_eq!(
        kind_from_message("Connection reset by peer"),
        NetError::Reset
    );
    assert_eq!(
        kind_from_message("Connection refused (os error 111)"),
        NetError::Connect
    );
    // One that says none of these is not guessed.
    assert_eq!(
        kind_from_message("error sending request: something odd"),
        NetError::Unknown
    );
    assert_eq!(proxy_kind("tunnel error: something odd"), NetError::Unknown);
}

#[test]
fn the_proxy_unusable_and_the_destination_refused_apart() {
    let send = "error sending request: client error (Connect)";
    for unusable in [
        "tunnel error: failed to create underlying connection: tcp connect error: Connection refused (os error 111)",
        "tunnel error: proxy authorization required",
        "tunnel error: unexpected end of file",
        "tunnel error: io error establishing tunnel: Connection reset by peer (os error 104)",
        "tunnel error: invalid proxy response: invalid HTTP version parsed",
        "proxy connect error: tcp connect error: Connection refused (os error 111)",
        "SOCKS error: failed to create underlying connection: tcp connect error: Connection refused (os error 111)",
        "SOCKS error: error during SOCKS handshake: Password auth failure, code: 1",
        "SOCKS error: error during SOCKS handshake: No acceptable auth methods",
        "SOCKS error: error during SOCKS handshake: Proxy server unreachable",
        "SOCKS error: io error during SOCKS handshake: early eof",
    ] {
        let message = format!("{send}: {unusable}");
        assert_eq!(
            proxy_kind(&message),
            NetError::ProxyUnavailable,
            "{unusable}"
        );
    }
    for refused in [
        "tunnel error: unsuccessful",
        "SOCKS error: error during SOCKS handshake: Connection refused",
        "SOCKS error: error during SOCKS handshake: Host unreachable",
        "SOCKS error: error during SOCKS handshake: Network unreachable",
        "SOCKS error: error during SOCKS handshake: Connection not allowed by ruleset",
        "SOCKS error: error during SOCKS handshake: TTL expired",
        "SOCKS error: error during SOCKS handshake: General SOCKS server failure",
    ] {
        let message = format!("{send}: {refused}");
        assert_eq!(proxy_kind(&message), NetError::ProxyConnect, "{refused}");
    }
    assert_eq!(
        proxy_kind("SOCKS error: failed to resolve DNS for SOCKS target: no record"),
        NetError::Dns
    );
}

/// An error that came from `source`.
#[derive(Debug, thiserror::Error)]
#[error("{what}")]
struct Wrapped {
    what: &'static str,
    #[source]
    source: Box<dyn std::error::Error + Send + Sync>,
}

#[test]
fn a_cause_is_found_by_its_type_however_deep() {
    let io = std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset by peer");
    let err = Wrapped {
        what: "error sending request",
        source: Box::new(Wrapped {
            what: "client error",
            source: Box::new(io),
        }),
    };
    let found = cause::<std::io::Error>(&err).expect("the reset beneath");
    assert_eq!(found.kind(), std::io::ErrorKind::ConnectionReset);
    // The error itself is its first cause.
    assert_eq!(
        cause::<Wrapped>(&err).map(|w| w.what),
        Some("error sending request")
    );
    assert!(cause::<std::fmt::Error>(&err).is_none());
}
