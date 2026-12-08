use super::*;

fn kind(text: &str) -> Option<NetError> {
    match net_error(text) {
        ScrapeError::Network { kind, .. } => Some(kind),
        _ => None,
    }
}

#[test]
fn the_browsers_net_errors() {
    assert_eq!(kind("net::ERR_NAME_NOT_RESOLVED"), Some(NetError::Dns));
    for unusable in [
        "net::ERR_PROXY_CONNECTION_FAILED",
        "net::ERR_PROXY_AUTH_UNSUPPORTED",
        "net::ERR_SOCKS_CONNECTION_FAILED",
        "net::ERR_PROXY_AUTH_REQUESTED",
    ] {
        assert_eq!(
            kind(unusable),
            Some(NetError::ProxyUnavailable),
            "{unusable}"
        );
    }
    // A browser tells no status of its proxy's answer: no refusal of the proxy's own is heard.
    for unreached in [
        "net::ERR_TUNNEL_CONNECTION_FAILED",
        "net::ERR_SOCKS_CONNECTION_HOST_UNREACHABLE",
    ] {
        assert_eq!(kind(unreached), Some(NetError::Connect), "{unreached}");
    }
    assert_eq!(kind("net::ERR_EMPTY_RESPONSE"), Some(NetError::Reset));
    assert_eq!(kind("net::ERR_CERT_AUTHORITY_INVALID"), Some(NetError::Tls));
    assert_eq!(kind("net::ERR_SSL_PROTOCOL_ERROR"), Some(NetError::Tls));
    assert_eq!(
        kind("net::ERR_CONNECTION_TIMED_OUT"),
        Some(NetError::Timeout)
    );
    assert_eq!(kind("net::ERR_CONNECTION_REFUSED"), Some(NetError::Connect));
    assert_eq!(kind("net::ERR_CONNECTION_RESET"), Some(NetError::Reset));
    assert_eq!(
        kind("net::ERR_HTTP2_PROTOCOL_ERROR"),
        Some(NetError::Reset),
        "a stream only the site resets"
    );
    assert_eq!(
        kind("net::ERR_TOO_MANY_REDIRECTS"),
        Some(NetError::Redirects)
    );
    assert_eq!(
        kind("net::ERR_INVALID_AUTH_CREDENTIALS"),
        Some(NetError::Credentials)
    );
    assert_eq!(kind("net::ERR_ABORTED"), None, "the browser's own");
    assert_eq!(net_kind("net::ERR_ABORTED"), None);
    assert_eq!(net_kind("net::ERR_BLOCKED_BY_CLIENT"), None);
    assert_eq!(
        kind("net::ERR_INVALID_HTTP_RESPONSE"),
        Some(NetError::Protocol)
    );
    // One none of these name is not guessed.
    assert_eq!(kind("net::ERR_SOMETHING_NEW"), Some(NetError::Unknown));
}

#[test]
fn what_the_browser_said_is_a_net_error_and_a_timeout_a_networks() {
    let said = cdp_error(cdp_pilot::Error::Message(
        "net::ERR_NAME_NOT_RESOLVED".into(),
    ));
    assert!(matches!(
        said,
        ScrapeError::Network {
            kind: NetError::Dns,
            ..
        }
    ));
    assert!(matches!(
        cdp_error(cdp_pilot::Error::Timeout),
        ScrapeError::Network {
            kind: NetError::Timeout,
            ..
        }
    ));
    let ScrapeError::Failed(engine) = cdp_error(cdp_pilot::Error::PageGone) else {
        panic!("the page gone is the engine's");
    };
    assert_eq!(engine.reason, nr_shared::model::FailureReason::Engine);
}
