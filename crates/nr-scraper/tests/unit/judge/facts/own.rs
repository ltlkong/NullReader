use super::*;

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        headers.append(*name, value.parse().unwrap());
    }
    headers
}

#[test]
fn a_redirect_ends_where_its_location_sends_it() {
    let h = headers(&[("location", "/check?to=%2Fapi")]);
    let r = OwnRequest::replied("https://shop.example/api/list?p=1", None, 302, &h);
    assert_eq!(r.final_url(), "https://shop.example/check?to=%2Fapi");
    // A `Location` on a reply that is no redirect sends it nowhere.
    let r = OwnRequest::replied("https://shop.example/api/list", None, 403, &h);
    assert_eq!(r.final_url(), "https://shop.example/api/list");
    // A tool that followed the redirects says where the reply came from.
    let from = Some("https://check.example/c");
    let r = OwnRequest::replied("https://shop.example/api/list", from, 403, &h);
    assert_eq!(r.final_url(), "https://check.example/c");
    assert_eq!(r.status(), Some(403));
    assert_eq!(OwnRequest::reset("https://shop.example/api").status(), None);
}

#[test]
fn what_is_kept_is_bounded() {
    let long = "v".repeat(HEADER_BYTES);
    let h = headers(&[
        ("x-first", "1"),
        ("x-long", &long),
        ("set-cookie", "sid=1; Path=/"),
        ("set-cookie", "seen=2"),
    ]);
    let address = format!("https://shop.example/api?q={}", "é".repeat(ADDRESS_BYTES));
    let r = OwnRequest::replied(&address, None, 403, &h).with_body(&vec![b'b'; BODY_BYTES * 2]);
    assert!(r.asked_url().len() <= ADDRESS_BYTES && r.final_url().len() <= ADDRESS_BYTES);
    let (kept, cookies, body) = r.reply().unwrap();
    assert!(kept.contains_key("x-first"));
    assert!(!kept.contains_key("x-long"), "past the budget");
    assert!(!kept.contains_key("set-cookie"), "only the cookies' names");
    // The long header used the budget up: nothing after it is kept.
    assert!(cookies.is_empty(), "{cookies:?}");
    assert_eq!(body.len(), BODY_BYTES);
    let h = headers(&[("set-cookie", "sid=1; Path=/"), ("set-cookie", "seen=2")]);
    let r = OwnRequest::replied("https://shop.example/api", None, 403, &h);
    assert_eq!(r.reply().unwrap().1, ["sid", "seen"]);
    // A reset request has no reply to hold a body.
    let reset = OwnRequest::reset("https://shop.example/api").with_body(b"x");
    assert!(reset.reply().is_none());
}
