use super::*;

/// The origin of the sessions' site.
const SITE: &str = "https://www.example.com";

fn cookie(name: &str, host_only: bool) -> Cookie {
    Cookie {
        name: name.into(),
        value: "v".into(),
        domain: "example.com".into(),
        host_only,
        path: "/".into(),
        expires: Some(now_secs() + 3600.0),
        secure: true,
        http_only: true,
        same_site: Some(SameSite::Lax),
    }
}

fn sorted(mut cookies: Vec<Cookie>) -> Vec<Cookie> {
    cookies.sort_by(|a, b| (&a.domain, &a.name).cmp(&(&b.domain, &b.name)));
    cookies
}

#[test]
fn jar_round_trip() {
    let jar = SessionJar::holding(&[cookie("shared", false), cookie("host", true)], SITE).unwrap();
    let back = sorted(jar.snapshot().unwrap());
    assert_eq!(back.len(), 2);
    assert_eq!((back[0].name.as_str(), back[0].host_only), ("host", true));
    assert_eq!(
        (back[1].name.as_str(), back[1].host_only),
        ("shared", false)
    );
    assert!(
        back.iter()
            .all(|c| c.secure && c.http_only && c.same_site == Some(SameSite::Lax))
    );
    assert!(
        back.iter()
            .all(|c| c.expires.unwrap() > now_secs() + 3500.0)
    );
}

#[test]
fn host_only_cookies_keep_the_host_that_set_them() {
    let jar = SessionJar::default();
    let set = |uri: &str, line: &'static str| {
        let value = HeaderValue::from_static(line);
        jar.set_cookies(&mut std::iter::once(&value), &uri.parse().unwrap());
    };
    set("https://a.example.com/x", "a=1; Path=/");
    set("https://cdn.other.org/y.js", "b=2; Path=/");
    set(
        "https://api.example.com/z",
        "c=3; Domain=example.com; Path=/",
    );
    let got: Vec<_> = sorted(jar.snapshot().unwrap())
        .into_iter()
        .map(|c| (c.domain, c.name, c.host_only))
        .collect();
    assert_eq!(
        got,
        vec![
            ("a.example.com".into(), "a".into(), true),
            ("cdn.other.org".into(), "b".into(), true),
            ("example.com".into(), "c".into(), false),
        ]
    );
}

#[test]
fn expired_cookies_are_not_replayed() {
    let mut old = cookie("old", true);
    old.expires = Some(1.0);
    assert!(
        SessionJar::holding(&[old], SITE)
            .unwrap()
            .snapshot()
            .unwrap()
            .is_empty()
    );
}

/// A session captured over https holds a cookie the site set on its host without `Secure` beside a
/// Secure one of the same name set on its domain.
#[test]
fn a_cookie_not_secure_beside_a_secure_one_of_its_name_is_held() {
    let shared = Cookie {
        name: "msToken".into(),
        ..cookie("", false)
    };
    let host = Cookie {
        domain: "www.example.com".into(),
        host_only: true,
        secure: false,
        value: "host".into(),
        ..shared.clone()
    };
    let jar = SessionJar::holding(&[shared, host], SITE).unwrap();
    let back = sorted(jar.snapshot().unwrap());
    let held: Vec<_> = back
        .iter()
        .map(|c| (c.domain.as_str(), c.value.as_str(), c.secure))
        .collect();
    assert_eq!(
        held,
        [
            ("example.com", "v", true),
            ("www.example.com", "host", false)
        ]
    );
}

#[test]
fn a_cookie_the_jar_refuses_fails_the_jar() {
    let mut bad = cookie("bad name", true);
    bad.value = "a;b".into();
    let err = SessionJar::holding(&[cookie("good", true), bad], SITE)
        .err()
        .expect("refused");
    assert!(err.contains("`bad name`"), "{err}");
}

#[test]
fn requester_cookies_go_beside_the_jars_which_win() {
    let jar = Arc::new(SessionJar::default());
    let value = HeaderValue::from_static("sid=jar; Path=/");
    jar.set_cookies(
        &mut std::iter::once(&value),
        &"http://a.com/".parse().unwrap(),
    );
    let store = WithRequesterCookies {
        jar: jar.clone(),
        host: "a.com".into(),
        cookies: requester_pairs(vec![
            ("sid".into(), String::new()),
            ("js".into(), "1".into()),
        ])
        .unwrap(),
    };
    let uri: Uri = "http://a.com/api".parse().unwrap();
    match store.cookies(&uri, Version::HTTP_11) {
        Cookies::Compressed(v) => assert_eq!(v, "sid=jar; js=1"),
        other => panic!("{other:?}"),
    }
    match store.cookies(&uri, Version::HTTP_2) {
        Cookies::Uncompressed(v) => assert_eq!(v, vec!["sid=jar", "js=1"]),
        other => panic!("{other:?}"),
    }
    // Another host gets the jar's only.
    let other: Uri = "http://b.com/".parse().unwrap();
    assert!(matches!(
        store.cookies(&other, Version::HTTP_11),
        Cookies::Empty
    ));
    // What the response sets lands in the session's jar.
    let value = HeaderValue::from_static("new=1; Path=/");
    store.set_cookies(&mut std::iter::once(&value), &uri);
    assert!(jar.snapshot().unwrap().iter().any(|c| c.name == "new"));
}

#[test]
fn a_cookie_not_ascii_is_sent_whole_over_http_1() {
    let store = WithRequesterCookies {
        jar: Arc::new(SessionJar::default()),
        host: "a.com".into(),
        cookies: requester_pairs(vec![("n".into(), "é".into()), ("js".into(), "1".into())])
            .unwrap(),
    };
    let uri: Uri = "http://a.com/".parse().unwrap();
    match store.cookies(&uri, Version::HTTP_11) {
        Cookies::Compressed(v) => assert_eq!(v.as_bytes(), "n=é; js=1".as_bytes()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_requester_cookie_that_makes_no_header_is_named() {
    let err = requester_pairs(vec![
        ("ok".into(), "1".into()),
        ("bad".into(), "a\nb".into()),
    ])
    .unwrap_err();
    assert!(err.contains("`bad`"), "{err}");
}

#[test]
fn a_host_only_cookie_whose_host_is_not_known_is_named() {
    let jar = SessionJar::default();
    // Set into the jar beneath the session, its host never told.
    jar.jar.add("lost=1; Path=/", "https://a.example.com/");
    let err = jar.snapshot().unwrap_err();
    assert!(err.contains("`lost`"), "{err}");
}
