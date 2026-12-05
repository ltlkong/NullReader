use super::*;

fn cookie(secure: bool, path: &str) -> Cookie {
    Cookie {
        name: "a".into(),
        value: "1".into(),
        domain: "example.com".into(),
        host_only: true,
        path: path.into(),
        expires: Some(100.0),
        secure,
        http_only: false,
        same_site: None,
    }
}

/// A cookie is set from the origin the browser set it on.
#[test]
fn a_cookie_is_set_from_its_sessions_site_scheme() {
    let site = "https://www.example.com";
    assert_eq!(cookie(true, "/a").origin_url(site), "https://example.com/a");
    assert_eq!(cookie(false, "").origin_url(site), "https://example.com/");
    let plain = "http://www.example.com:8080";
    assert_eq!(cookie(false, "/").origin_url(plain), "http://example.com/");
    assert_eq!(cookie(true, "/").origin_url(plain), "https://example.com/");
}

#[test]
fn expiry() {
    assert!(cookie(true, "/").is_expired(100.0));
    assert!(!cookie(true, "/").is_expired(99.0));
    assert_eq!(Cookie::bare_domain(".example.com"), "example.com");
}
