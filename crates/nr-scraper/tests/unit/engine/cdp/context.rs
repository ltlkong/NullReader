use super::*;

#[test]
fn proxied_context_sends_loopback_through_the_proxy() {
    let p = options(Some("http://127.0.0.1:41000".into()));
    assert_eq!(p.proxy_server.as_deref(), Some("http://127.0.0.1:41000"));
    assert_eq!(p.proxy_bypass_list.as_deref(), Some("<-loopback>"));
    assert_eq!(p.dispose_on_detach, Some(true));
}

#[test]
fn direct_context_has_no_proxy_settings() {
    let p = options(None);
    assert!(p.proxy_server.is_none() && p.proxy_bypass_list.is_none());
    assert_eq!(p.dispose_on_detach, Some(true));
}
