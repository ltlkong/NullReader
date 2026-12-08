use std::sync::Arc;

use bytes::Bytes;
use http::HeaderMap;
use nr_shared::model::Means;
use nr_shared::time::Clock;
use nr_testing::site::Refuses;

use crate::judge::judges::{judge_with_rules, wait};
use crate::judge::{Judge, Judgement, Limits, OwnRequest, Reply, Unjudged};

const RULES: &str = r#"
- id: own-refused-by-v
  vendor: v
  means: blocked
  of: own-request
  when:
    - status: 403
    - header: { name: x-v }
- id: own-asks-check
  means: challenged
  check: passes-by-itself
  of: own-request
  when:
    - body: { matches: '"check"\s*:' }
    - not: { cookie: { is: passed } }
- id: own-sent-to-check
  means: blocked
  of: own-request
  when:
    - status: [300, 399]
    - url: check-address
    - asked_url: { matches: '/api/' }
- id: page-refused
  means: refused
  when: [status: 403]
"#;

const PAGE: &str = "<html><body><main><h1>A page</h1><p>Its words.</p></main></body></html>";

fn judged(status: u16, own: &[OwnRequest]) -> Option<Judgement> {
    let judge = judge_with_rules(RULES);
    let reply = Reply {
        status,
        headers: &HeaderMap::new(),
        asked_url: "https://shop.example/list",
        final_url: "https://shop.example/list",
    };
    wait(judge.drawn(reply, Bytes::from_static(PAGE.as_bytes()), None, own, None))
        .expect("the page is judged")
        .held
        .judgement
}

fn replied(status: u16, headers: &[(&'static str, &str)]) -> OwnRequest {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        map.append(*name, value.parse().unwrap());
    }
    OwnRequest::replied("https://shop.example/api/items", None, status, &map)
}

fn rule(judgement: Option<Judgement>) -> Option<(String, Means, Option<String>)> {
    judgement.map(|j| (j.rule, j.means, j.vendor))
}

#[test]
fn a_rule_of_own_requests_holds_when_one_request_holds_all_of_it() {
    let held = (
        "own-refused-by-v".to_string(),
        Means::Blocked,
        Some("v".to_string()),
    );
    // One of the requests holds it, whatever the others are.
    let own = [
        replied(500, &[]),
        OwnRequest::reset("https://shop.example/api/prices"),
        replied(403, &[("x-v", "1")]),
    ];
    assert_eq!(rule(judged(200, &own)), Some(held));
    // None does: not the status of one with the header of another.
    let own = [replied(403, &[]), replied(429, &[("x-v", "1")])];
    assert_eq!(rule(judged(200, &own)), None);
    // No own requests: no such rule holds.
    assert_eq!(rule(judged(200, &[])), None);
}

#[test]
fn it_reads_the_requests_and_not_the_pages_reply() {
    // The page's own 403 is the page's; the header is no own request's.
    let got = rule(judged(403, &[replied(200, &[("x-v", "1")])]));
    assert_eq!(got.map(|g| g.0).as_deref(), Some("page-refused"));
    // An own request's 403 is not the page's.
    assert_eq!(rule(judged(200, &[replied(403, &[])])), None);
}

#[test]
fn it_reads_the_start_of_a_requests_body_each_its_own() {
    let asks = replied(403, &[]).with_body(br#"{"check": "press"}"#);
    let plain = replied(403, &[]).with_body(br#"{"error": "no"}"#);
    // Whichever comes first: one request's answer is not another's.
    for own in [[plain.clone(), asks.clone()], [asks.clone(), plain.clone()]] {
        let got = rule(judged(200, &own));
        assert_eq!(got.map(|g| g.0).as_deref(), Some("own-asks-check"));
    }
    assert_eq!(rule(judged(200, &[plain])), None);
    let passed = replied(403, &[("set-cookie", "passed=1")]).with_body(br#"{"check": 1}"#);
    assert_eq!(rule(judged(200, &[passed])), None);
    // Past the start that is kept, a body is not read.
    let mut long = vec![b' '; 1 << 20];
    long.extend_from_slice(br#"{"check": 1}"#);
    assert_eq!(
        rule(judged(200, &[replied(403, &[]).with_body(&long)])),
        None
    );
}

#[test]
fn it_reads_the_requests_two_addresses() {
    let sent = replied(302, &[("location", "/captcha/verify")]);
    let got = rule(judged(200, &[sent]));
    assert_eq!(got.map(|g| g.0).as_deref(), Some("own-sent-to-check"));
    let elsewhere = replied(302, &[("location", "/api/v2/items")]);
    assert_eq!(rule(judged(200, &[elsewhere])), None);
}

#[test]
fn a_reset_request_holds_no_rule() {
    let own = [OwnRequest::reset("https://shop.example/api/items")];
    assert_eq!(rule(judged(200, &own)), None);
}

/// A rule of own requests that reads whether a request was sent home, of addresses the URL cleaning
/// rules refuse, is unanswered unless another request holds it.
#[test]
fn a_rule_unanswered_of_a_request_fails_the_judgement_unless_another_holds_it() {
    let yaml =
        "- id: own-sent-home\n  means: blocked\n  of: own-request\n  when: [url: sent-home]\n";
    let judge = Judge::new(
        nr_shared::seed::Held::new(crate::judge::judges::with_rules(yaml)),
        Limits::default(),
        Arc::new(Refuses("shop.example")),
        Clock::simulated(crate::judge::judges::JUDGED_AT_MS),
    );
    let judged = |own: &[OwnRequest]| {
        let reply = Reply {
            status: 200,
            headers: &HeaderMap::new(),
            asked_url: "https://shop.example/list",
            final_url: "https://shop.example/list",
        };
        wait(judge.drawn(reply, Bytes::from_static(PAGE.as_bytes()), None, own, None))
            .map(|judged| rule(judged.held.judgement))
    };
    let home =
        |asked: &str, home: &str| OwnRequest::replied(asked, Some(home), 200, &HeaderMap::new());
    let unanswered = judged(&[home(
        "https://shop.example/api/items",
        "https://shop.example/",
    )]);
    assert!(
        matches!(&unanswered, Err(Unjudged::Address { rule, .. }) if rule == "own-sent-home"),
        "{unanswered:?}"
    );
    // Another site's request is cleaned, and holds it.
    let held = judged(&[
        home("https://shop.example/api/items", "https://shop.example/"),
        home("https://other.example/api", "https://other.example/"),
    ]);
    assert_eq!(held.unwrap().map(|g| g.0).as_deref(), Some("own-sent-home"));
}
