use super::*;

#[test]
fn a_context_is_made_with_what_it_is_given_and_nothing_else() {
    let p = ContextOptions {
        proxy_server: Some("http://127.0.0.1:41000".into()),
        proxy_bypass_list: Some("<-loopback>".into()),
        dispose_on_detach: Some(true),
    }
    .params();
    assert_eq!(p.proxy_server.as_deref(), Some("http://127.0.0.1:41000"));
    assert_eq!(p.proxy_bypass_list.as_deref(), Some("<-loopback>"));
    assert_eq!(p.dispose_on_detach, Some(true));
    let bare = ContextOptions::default().params();
    assert_eq!(
        serde_json::to_value(&bare).unwrap(),
        serde_json::json!({}),
        "nothing the caller did not ask for"
    );
}

#[test]
fn a_grant_sets_its_one_permission_and_no_other() {
    use chromey::Method;

    let grant = granted(Permission::Geolocation, Some(BrowserContextId::new("CTX")));
    assert_eq!(grant.identifier(), "Browser.setPermission");
    assert_eq!(
        serde_json::to_value(&grant).unwrap(),
        serde_json::json!({
            "permission": {"name": "geolocation"},
            "setting": "granted",
            "browserContextId": "CTX"
        })
    );
}
