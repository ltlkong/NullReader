use super::*;

#[test]
fn masks_userinfo() {
    assert_eq!(
        mask_text("http://user:pw@host:8080"),
        "http://***@host:8080"
    );
    assert_eq!(
        mask_text("socks5h://u-session-{session}:p@gw.example:7000/x"),
        "socks5h://***@gw.example:7000/x"
    );
    // `@` inside the password: everything up to the last `@` is userinfo.
    assert_eq!(mask_text("http://u:p@ss@host"), "http://***@host");
    assert_eq!(mask_text("http://token@host"), "http://***@host");
}

#[test]
fn leaves_clean_urls_and_paths() {
    assert_eq!(mask_text("http://host:8080/a@b"), "http://host:8080/a@b");
    assert_eq!(mask_text("no url here"), "no url here");
    assert_eq!(mask_text("http://host?x=a@b"), "http://host?x=a@b");
}

#[test]
fn masks_inside_prose() {
    assert_eq!(
        mask_text("connect to http://a:b@h1:1 failed, then (https://c:d@h2) too"),
        "connect to http://***@h1:1 failed, then (https://***@h2) too"
    );
}

#[test]
fn masks_schemeless_urls() {
    assert_eq!(mask_url("user:pw@host:1"), "***@host:1");
    assert_eq!(mask_url("host:1/a@b"), "host:1/a@b");
}

#[test]
fn removes_a_proxy_address_from_text() {
    let url = "http://user-session-ab:pw@gw.example:7000";
    let text = mask_text("proxy http://user-session-ab:pw@gw.example:7000 refused (gw.example)");
    assert_eq!(
        without_proxy_address(&text, url),
        "proxy http://***@[proxy] refused ([proxy])"
    );
    // A short host is only replaced where it is a whole name.
    assert_eq!(
        without_proxy_address("connect to isp:3128 failed: display isp", "http://isp:3128"),
        "connect to [proxy] failed: display [proxy]"
    );
    assert_eq!(
        without_proxy_address("ispx, isp.example and isp.", "http://isp"),
        "ispx, isp.example and [proxy]."
    );
}
