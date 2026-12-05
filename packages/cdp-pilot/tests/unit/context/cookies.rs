use super::*;

#[test]
fn a_cookie_is_put_in_as_given() {
    let set = SetCookie {
        name: "a".into(),
        value: "b".into(),
        url: Some("https://example.com/".into()),
        path: Some("/".into()),
        secure: Some(true),
        http_only: Some(true),
        expires: Some(10.0),
        same_site: Some(SameSite::Lax),
        ..SetCookie::default()
    };
    assert_eq!(
        serde_json::to_value(set.cdp()).unwrap(),
        serde_json::json!({
            "name": "a", "value": "b", "url": "https://example.com/", "path": "/",
            "secure": true, "httpOnly": true, "expires": 10.0, "sameSite": "Lax"
        })
    );
}
