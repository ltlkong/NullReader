use super::*;

#[test]
fn a_host_only_cookie_goes_by_its_url_a_domain_cookie_by_its_domain() {
    let c = Cookie {
        name: "a".into(),
        value: "b".into(),
        domain: "example.com".into(),
        host_only: true,
        path: "/".into(),
        expires: Some(10.0),
        secure: true,
        http_only: true,
        same_site: Some(SameSite::Lax),
    };
    let site = "https://www.example.com";
    let p = to_param(&c, site);
    assert_eq!(p.url.as_deref(), Some("https://example.com/"));
    assert!(p.domain.is_none());
    // One not Secure, of a session captured over https, is set over https.
    let plain = Cookie {
        secure: false,
        ..c.clone()
    };
    assert_eq!(
        to_param(&plain, site).url.as_deref(),
        Some("https://example.com/")
    );
    let mut shared = c.clone();
    shared.host_only = false;
    let p = to_param(&shared, site);
    assert!(p.url.is_none());
    assert_eq!(p.domain.as_deref(), Some(".example.com"));
}

#[test]
fn a_browser_cookie_is_the_bases() {
    let held = cdp_pilot::Cookie {
        name: "a".into(),
        value: "b".into(),
        domain: ".example.com".into(),
        path: "/".into(),
        expires: -1.0,
        session: true,
        secure: true,
        http_only: false,
        same_site: Some(cdp_pilot::SameSite::None),
    };
    let c = from_pilot(&held);
    assert_eq!(c.domain, "example.com");
    assert!(!c.host_only);
    assert_eq!(c.expires, None);
    assert_eq!(c.same_site, Some(SameSite::None));
    let host = cdp_pilot::Cookie {
        domain: "example.com".into(),
        session: false,
        expires: 20.0,
        ..held
    };
    let c = from_pilot(&host);
    assert!(c.host_only);
    assert_eq!(c.expires, Some(20.0));
}

#[test]
fn a_cookie_the_browser_did_not_keep_is_named() {
    let cookie = |name: &str, value: &str| Cookie {
        name: name.into(),
        value: value.into(),
        domain: "example.com".into(),
        host_only: false,
        path: "/".into(),
        expires: None,
        secure: true,
        http_only: false,
        same_site: None,
    };
    let (a, b) = (cookie("a", "1"), cookie("b", "2"));
    let mut held = vec![cookie("a", "1"), cookie("b", "2")];
    held[0].domain = "EXAMPLE.com".into();
    assert!(missing(&[&a, &b], &held).is_none());
    held[1].value = "other".into();
    assert_eq!(missing(&[&a, &b], &held).map(|c| &c.name), Some(&b.name));
    held[1] = cookie("b", "2");
    held[1].host_only = true;
    assert_eq!(missing(&[&a, &b], &held).map(|c| &c.name), Some(&b.name));
}
