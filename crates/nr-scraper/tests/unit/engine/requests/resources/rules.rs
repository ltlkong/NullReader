use std::time::{Duration, UNIX_EPOCH};

use http::{HeaderName, HeaderValue};
use nr_shared::resources::{HEAD_KEPT_AT_MOST_MS, Kept, head_kept_ms};

use super::*;

const URL: &str = "https://a.example/static/app.js";
const YEAR: &str = "public, max-age=31536000";

fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000 + secs)
}

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.append(
            HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_str(value).unwrap(),
        );
    }
    map
}

fn get(headers: &HeaderMap) -> Request<'_> {
    Request {
        method: "GET",
        url: URL,
        headers,
    }
}

fn ended(status: u16, response: &[(&str, &str)]) -> Ended {
    Ended {
        headers: headers(response),
        ..Ended::answered(status)
    }
}

/// Whether a response with `response` headers to a GET of [`URL`] with `request` headers is kept,
/// sent with cookies or not.
fn kept(request: &[(&str, &str)], ended: &Ended, with_cookies: bool, hashed: bool) -> bool {
    let request = headers(request);
    keeping(&get(&request), ended, with_cookies, hashed, at(0)).is_some()
}

fn plain(ended: &Ended) -> bool {
    kept(&[], ended, false, false)
}

#[test]
fn a_get_of_the_whole_file_with_a_browsers_headers_alone_is_shared() {
    let browser = headers(&[
        ("accept", "*/*"),
        ("Sec-Fetch-Dest", "script"),
        ("sec-ch-ua", "\"Browser\""),
        ("referer", "https://a.example/"),
    ]);
    assert!(shareable("GET", &browser));
    assert!(!shareable("POST", &browser));
    assert!(!shareable("GET", &headers(&[("range", "bytes=0-9")])));
    assert!(!shareable(
        "GET",
        &headers(&[("x-requested-with", "XMLHttpRequest")])
    ));
}

#[test]
fn rule_1_a_whole_200_not_redirected() {
    assert!(plain(&ended(200, &[("cache-control", YEAR)])));
    assert!(!plain(&ended(203, &[("cache-control", YEAR)])));
    let same = Ended {
        from: Some(format!("{URL}#x")),
        ..ended(200, &[("cache-control", YEAR)])
    };
    assert!(plain(&same));
    let moved = Ended {
        from: Some("https://a.example/static/app.2.js".into()),
        ..ended(200, &[("cache-control", YEAR)])
    };
    assert!(!plain(&moved));
}

#[test]
fn rule_2_no_cookie_set_and_none_varied_by() {
    assert!(plain(&ended(
        200,
        &[("cache-control", YEAR), ("vary", "Accept-Encoding")]
    )));
    assert!(!plain(&ended(
        200,
        &[("cache-control", YEAR), ("set-cookie", "a=1")]
    )));
    assert!(!plain(&ended(
        200,
        &[("cache-control", YEAR), ("vary", "Accept-Encoding, Cookie")]
    )));
}

#[test]
fn rule_3_the_requests_origin_may_read_it() {
    let year = ended(200, &[("cache-control", YEAR)]);
    assert!(kept(
        &[("origin", "https://a.example")],
        &year,
        false,
        false
    ));
    assert!(!kept(
        &[("origin", "https://b.example")],
        &year,
        false,
        false
    ));
    let any = ended(
        200,
        &[
            ("cache-control", YEAR),
            ("access-control-allow-origin", "*"),
        ],
    );
    assert!(kept(&[("origin", "https://b.example")], &any, false, false));
    let that = ended(
        200,
        &[
            ("cache-control", YEAR),
            ("access-control-allow-origin", "https://b.example"),
        ],
    );
    assert!(kept(
        &[("origin", "https://b.example")],
        &that,
        false,
        false
    ));
    assert!(!kept(
        &[("origin", "https://c.example")],
        &that,
        false,
        false
    ));
}

#[test]
fn rule_4_its_body_comes_as_its_bytes() {
    let with = |content_type| {
        plain(&ended(
            200,
            &[("cache-control", YEAR), ("content-type", content_type)],
        ))
    };
    assert!(with("text/javascript; charset=utf-8"));
    assert!(with("text/css; charset=\"UTF-8\""));
    assert!(with("font/woff2"));
    assert!(!with("text/javascript; charset=iso-8859-1"));
    assert!(!with("nonsense"));
    assert!(!with("text/"), "a type with no subtype does not parse");
}

#[test]
fn rule_5_a_shared_cache_may_store_it_and_it_is_fresh() {
    assert!(plain(&ended(200, &[("cache-control", "max-age=60")])));
    assert!(!plain(&ended(
        200,
        &[("cache-control", "private, max-age=60")]
    )));
    assert!(!plain(&ended(200, &[("cache-control", "no-store")])));
    assert!(!plain(&ended(200, &[("cache-control", "max-age=0")])));
    assert!(!plain(&ended(200, &[])));
}

#[test]
fn rule_6_no_vendors_script_by_its_text() {
    assert!(keeps_body(b"var a;", false));
    assert!(!keeps_body(b"var a;", true));
}

#[test]
fn rule_7_no_larger_than_the_most_body_bytes() {
    let most = MOST_BODY_BYTES;
    assert!(keeps_body(&vec![b'a'; most], false));
    assert!(!keeps_body(&vec![b'a'; most + 1], false));
}

#[test]
fn rule_8_sent_with_cookies_only_every_visitors_alike() {
    let day = ended(200, &[("cache-control", "public, max-age=86400")]);
    assert!(kept(&[], &day, true, false));
    let hour = ended(200, &[("cache-control", "public, max-age=3600")]);
    assert!(!kept(&[], &hour, true, false));
    // Its address names its content, and it is fresh by its named lifetime.
    assert!(kept(&[], &hour, true, true));
    // A lifetime guessed from `Last-Modified` names none.
    let guessed = ended(
        200,
        &[
            ("date", "Fri, 15 Jan 2027 08:00:00 GMT"),
            ("last-modified", "Tue, 05 Jan 2027 08:00:00 GMT"),
        ],
    );
    assert!(plain(&guessed));
    assert!(!kept(&[], &guessed, true, true));
}

#[test]
fn rule_9_the_cookie_state_is_its_pairs_in_one_order() {
    let a = cookie_state(&[("b".into(), "2".into()), ("a".into(), "1".into())]);
    let b = cookie_state(&[("a".into(), "1".into()), ("b".into(), "2".into())]);
    assert_eq!(a, "a=1; b=2");
    assert_eq!(a, b);
    assert_ne!(
        a,
        cookie_state(&[("a".into(), "1".into()), ("b".into(), "3".into())])
    );
    assert_eq!(cookie_state(&[]), "");
}

#[test]
fn a_head_is_kept_for_its_freshness_a_week_at_most() {
    let none = HeaderMap::new();
    let year = ended(200, &[("cache-control", YEAR)]);
    let keeping = keeping(&get(&none), &year, false, false, at(0)).unwrap();
    assert_eq!(
        head_kept_ms(keeping.policy.time_to_live(at(0))),
        HEAD_KEPT_AT_MOST_MS
    );
    let minute = ended(200, &[("cache-control", "max-age=60")]);
    let keeping = super::keeping(&get(&none), &minute, false, false, at(0)).unwrap();
    assert_eq!(head_kept_ms(keeping.policy.time_to_live(at(0))), 60_000);
}

fn head(policy: &Policy, brought_by: &[&str]) -> Head {
    Head {
        kept: Kept {
            policy: policy.to_json().unwrap(),
            every_visitor_alike: true,
            digest: "d".into(),
            body: "r/20270115/d".into(),
        },
        brought_by: brought_by
            .iter()
            .map(std::string::ToString::to_string)
            .collect(),
    }
}

#[test]
fn a_body_is_given_once_two_contexts_agree_and_while_it_is_fresh() {
    let none = HeaderMap::new();
    let policy = Policy::of(
        &get(&none),
        200,
        &headers(&[("cache-control", "max-age=600")]),
        at(0),
    )
    .unwrap();
    assert!(!agreed(&head(&policy, &["a"])));
    assert!(serves(&head(&policy, &["a"]), &policy, &get(&none), at(1)).is_none());
    let both = head(&policy, &["a", "b"]);
    assert!(agreed(&both));
    let given = serves(&both, &policy, &get(&none), at(5)).expect("given");
    assert_eq!(given.get("age").unwrap(), "5");
    assert!(serves(&both, &policy, &get(&none), at(601)).is_none());
}

#[test]
fn a_body_whose_varied_header_differs_is_not_given() {
    let english = headers(&[("accept-language", "en")]);
    let policy = Policy::of(
        &get(&english),
        200,
        &headers(&[
            ("cache-control", "max-age=600"),
            ("vary", "accept-language"),
        ]),
        at(0),
    )
    .unwrap();
    let both = head(&policy, &["a", "b"]);
    assert!(serves(&both, &policy, &get(&english), at(1)).is_some());
    let german = headers(&[("accept-language", "de")]);
    assert!(serves(&both, &policy, &get(&german), at(1)).is_none());
}

#[test]
fn the_store_wants_a_sighting_it_does_not_hold_until_it_is_agreed() {
    let none = HeaderMap::new();
    let policy = Policy::of(
        &get(&none),
        200,
        &headers(&[("cache-control", "max-age=600")]),
        at(0),
    )
    .unwrap();
    assert!(wants_bringing(None, "a"));
    assert!(!wants_bringing(Some(&head(&policy, &["a"])), "a"));
    assert!(wants_bringing(Some(&head(&policy, &["a"])), "b"));
    assert!(!wants_bringing(Some(&head(&policy, &["a", "b"])), "c"));
}
