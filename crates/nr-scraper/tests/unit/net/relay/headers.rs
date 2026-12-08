use http::HeaderValue;

use super::*;

fn map(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.append(HeaderName::from_static(k), HeaderValue::from_static(v));
    }
    h
}

fn names(headers: &HeaderMap) -> Vec<&str> {
    let mut names: Vec<_> = headers.keys().map(http::HeaderName::as_str).collect();
    names.sort_unstable();
    names
}

#[test]
fn session_and_hop_headers_are_dropped_and_the_rest_kept() {
    let page = map(&[
        ("user-agent", "Renderer-a"),
        ("sec-ch-ua", "x"),
        ("accept-language", "fr"),
        ("accept-encoding", "gzip"),
        ("host", "a.com"),
        ("content-length", "3"),
        ("cookie", "a=1"),
        ("proxy-connection", "keep-alive"),
        ("proxy-authorization", "Basic eA=="),
        ("connection", "keep-alive"),
        ("content-type", "application/json"),
        ("x-token", "t"),
        ("origin", "https://a.com"),
        ("referer", "https://a.com/p"),
    ]);
    let out = request_headers(&page);
    assert_eq!(
        names(&out),
        vec!["content-type", "origin", "referer", "x-token"],
        "{out:?}"
    );
}

#[test]
fn cookie_pairs() {
    let page = map(&[("cookie", "a=1; b = x=y ;bad; =v")]);
    assert_eq!(
        page_cookies(&page),
        vec![("a".into(), "1".into()), ("b".into(), "x=y".into())]
    );
}

#[test]
fn responses_lose_wire_and_hop_headers_and_keep_their_cookies() {
    let out = response_headers(&map(&[
        ("content-type", "text/javascript"),
        ("content-encoding", "br"),
        ("content-length", "10"),
        ("transfer-encoding", "chunked"),
        ("connection", "close"),
        ("keep-alive", "timeout=5"),
        ("set-cookie", "a=1"),
        ("cache-control", "no-store"),
    ]));
    assert_eq!(names(&out), vec!["cache-control", "content-type", "set-cookie"]);
}
