use super::*;

/// The base seed's prefetch headers.
fn prefetch() -> Prefetch {
    crate::judge::judges::base()
        .set()
        .activity()
        .prefetch
        .clone()
}

fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(*name, value.parse().unwrap());
    }
    headers
}

#[test]
fn a_prefetch_is_told_by_its_headers() {
    for said in [
        headers(&[("sec-purpose", "prefetch")]),
        headers(&[("sec-purpose", "Prefetch;Prerender")]),
        headers(&[("purpose", "prefetch")]),
        headers(&[("next-router-prefetch", "1")]),
    ] {
        let p = prefetch();
        assert_eq!(RequestKind::Data.told(&said, &p), RequestKind::Prefetch);
        assert_eq!(RequestKind::Other.told(&said, &p), RequestKind::Prefetch);
        // A document asked ahead stays a document.
        assert_eq!(RequestKind::Document.told(&said, &p), RequestKind::Document);
    }
}

#[test]
fn an_ordinary_request_is_no_prefetch() {
    for said in [
        HeaderMap::new(),
        headers(&[("sec-purpose", "prerender")]),
        headers(&[("accept", "text/html")]),
    ] {
        assert_eq!(
            RequestKind::Data.told(&said, &prefetch()),
            RequestKind::Data
        );
    }
}

#[test]
fn an_address_s_extension_tells_its_kind() {
    let kind = |u: &str| RequestKind::by_extension(&Url::parse(u).unwrap());
    assert_eq!(kind("https://a.test/i/logo.PNG"), Some(RequestKind::Image));
    assert_eq!(
        kind("https://a.test/icons.svg?v=2"),
        Some(RequestKind::Image)
    );
    assert_eq!(kind("https://a.test/f.woff2"), Some(RequestKind::Font));
    assert_eq!(kind("https://a.test/v.webm"), Some(RequestKind::Media));
    assert_eq!(kind("https://a.test/app.mjs"), Some(RequestKind::Script));
    assert_eq!(kind("https://a.test/s.css"), Some(RequestKind::Style));
    assert_eq!(kind("https://a.test/api/items"), None);
    assert_eq!(kind("https://a.test/img.png/"), None);
}
