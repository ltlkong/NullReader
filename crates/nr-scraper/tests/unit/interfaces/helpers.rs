use super::*;

fn seed(kind: ProxyKind, url: Option<&str>) -> ProxyRef {
    ProxyRef {
        id: "s".into(),
        kind,
        sticky_ms: None,
        url: url.map(str::to_string),
        market: None,
        place: None,
        group: None,
        exit_ip: None,
        token: None,
    }
}

#[test]
fn local_seed_connects_directly() {
    assert_eq!(proxy_url(None).unwrap(), None);
    assert_eq!(
        proxy_url(Some(&seed(ProxyKind::Local, None))).unwrap(),
        None
    );
    let f = proxy_url(Some(&seed(ProxyKind::Local, Some("http://p:1")))).unwrap_err();
    assert_eq!(f.reason, FailureReason::Internal);
}

#[test]
fn isp_seed_uses_its_url() {
    let isp = seed(ProxyKind::Isp, Some("http://u:p@isp.example:3128"));
    assert_eq!(
        proxy_url(Some(&isp)).unwrap(),
        Some("http://u:p@isp.example:3128")
    );
    assert_eq!(
        proxy_url(Some(&seed(ProxyKind::Isp, None)))
            .unwrap_err()
            .reason,
        FailureReason::Internal
    );
}

#[test]
fn rotating_seed_needs_substituted_session() {
    let ok = seed(
        ProxyKind::Rotating,
        Some("http://user-session-ab12:pw@gw.example:7000"),
    );
    assert_eq!(
        proxy_url(Some(&ok)).unwrap(),
        Some("http://user-session-ab12:pw@gw.example:7000")
    );
    let raw = seed(
        ProxyKind::Rotating,
        Some("http://user-session-{session}:pw@gw.example:7000"),
    );
    assert_eq!(
        proxy_url(Some(&raw)).unwrap_err().reason,
        FailureReason::Internal
    );
}

#[test]
fn an_exit_splits_its_credentials() {
    let p = Exit::parse("http://user%40x:p%3Ass@10.0.0.1:8080").unwrap();
    assert_eq!(p.server(), "http://10.0.0.1:8080");
    assert_eq!(
        (p.scheme.as_str(), p.host.as_str(), p.port),
        ("http", "10.0.0.1", 8080)
    );
    assert_eq!(p.username.as_deref(), Some("user@x"));
    assert_eq!(p.password.as_deref(), Some("p:ss"));
    assert!(p.has_credentials());
}

#[test]
fn an_exit_shows_no_credential() {
    let p = Exit::parse("http://user:secret@10.0.0.1:8080").unwrap();
    let shown = format!("{p:?}");
    assert!(shown.contains("http://10.0.0.1:8080"), "{shown}");
    assert!(
        !shown.contains("user") && !shown.contains("secret"),
        "{shown}"
    );
}

#[test]
fn a_step_out_directly_has_no_exit() {
    assert_eq!(Exit::of_seed(None).unwrap(), None);
    assert_eq!(
        Exit::of_seed(Some(&seed(ProxyKind::Local, None))).unwrap(),
        None
    );
}

#[test]
fn a_seed_exit_is_its_url() {
    let isp = seed(ProxyKind::Isp, Some("http://u:p@isp.example:3128"));
    let ep = Exit::of_seed(Some(&isp)).unwrap().unwrap();
    assert_eq!(
        (ep.server().as_str(), ep.username.as_deref()),
        ("http://isp.example:3128", Some("u"))
    );
    let bad = Exit::of_seed(Some(&seed(ProxyKind::Isp, Some("::nope")))).unwrap_err();
    assert_eq!(bad.reason, FailureReason::ProxyUnavailable);
    let ok = seed(
        ProxyKind::Rotating,
        Some("http://user-session-ab12:pw@gw.example:7000"),
    );
    let ep = Exit::of_seed(Some(&ok)).unwrap().unwrap();
    assert_eq!(ep.username.as_deref(), Some("user-session-ab12"));
}

#[test]
fn a_plain_exit() {
    let p = Exit::parse("socks5://proxy.local:1080").unwrap();
    assert_eq!(p.server(), "socks5://proxy.local:1080");
    assert!(!p.has_credentials());
    assert!(Exit::parse("not a url").is_err());
}
