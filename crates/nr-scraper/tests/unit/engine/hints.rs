use http::HeaderValue;

use super::*;

fn accept_ch(value: &'static str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("accept-ch", HeaderValue::from_static(value));
    headers
}

#[test]
fn hints_are_kept_per_origin_from_https_navigations() {
    let asked = AskedHints::default();
    asked.observe(
        "https://a.com/x",
        &accept_ch("Sec-CH-UA-Arch, sec-ch-ua-model, Viewport-Width"),
    );
    asked.observe("http://b.com/", &accept_ch("Sec-CH-UA-Arch"));
    assert_eq!(
        asked.for_url("https://a.com/other.js"),
        BTreeSet::from([Hint::Arch, Hint::Model])
    );
    assert!(asked.for_url("https://a.com:8443/").is_empty());
    assert!(asked.for_url("http://b.com/").is_empty());
    // A later Accept-CH replaces what the origin asked.
    asked.observe("https://a.com/y", &accept_ch("Sec-CH-UA-Bitness"));
    assert_eq!(
        asked.for_url("https://a.com/"),
        BTreeSet::from([Hint::Bitness])
    );
    // A response without one changes nothing.
    asked.observe("https://a.com/z", &HeaderMap::new());
    assert_eq!(
        asked.for_url("https://a.com/"),
        BTreeSet::from([Hint::Bitness])
    );
}

#[test]
fn what_a_session_recorded_is_where_a_step_starts_and_round_trips() {
    let recorded = AskedByOrigin::from([(
        "https://a.com".to_string(),
        BTreeSet::from([Hint::Arch, Hint::FullVersionList]),
    )]);
    let asked = AskedHints::from(&recorded);
    assert_eq!(
        asked.for_url("https://a.com/x"),
        BTreeSet::from([Hint::Arch, Hint::FullVersionList])
    );
    let json = serde_json::to_string(&asked.recorded()).unwrap();
    assert_eq!(
        json,
        r#"{"https://a.com":["sec-ch-ua-arch","sec-ch-ua-full-version-list"]}"#
    );
    let back: AskedByOrigin = serde_json::from_str(&json).unwrap();
    assert_eq!(back, recorded);
}
