use super::*;

#[test]
fn client_headers() {
    for name in [
        "user-agent",
        "accept-language",
        "accept-encoding",
        "sec-ch-ua",
        "sec-ch-ua-platform",
        "sec-ch-ua-mobile",
    ] {
        assert!(is_client_header(&HeaderName::from_static(name)), "{name}");
    }
    for name in [
        "accept",
        "content-type",
        "origin",
        "sec-ch-prefers-color-scheme",
    ] {
        assert!(!is_client_header(&HeaderName::from_static(name)), "{name}");
    }
}
