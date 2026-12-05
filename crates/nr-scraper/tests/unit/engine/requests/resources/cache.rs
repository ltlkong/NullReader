use std::time::{Duration, UNIX_EPOCH};

use http::HeaderValue;

use super::*;

const URL: &str = "https://a.example/static/app.js";
const DAY: Duration = Duration::from_hours(24);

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

fn policy(response: &[(&str, &str)]) -> Policy {
    let none = HeaderMap::new();
    Policy::of(&get(&none), 200, &headers(response), at(0)).unwrap()
}

#[test]
fn a_shared_cache_stores_public_and_not_private_or_no_store() {
    assert!(policy(&[("cache-control", "public, max-age=600")]).storable());
    assert!(policy(&[("cache-control", "max-age=600")]).storable());
    assert!(!policy(&[("cache-control", "private, max-age=600")]).storable());
    assert!(!policy(&[("cache-control", "no-store")]).storable());
}

#[test]
fn s_maxage_counts_for_a_shared_cache() {
    let p = policy(&[("cache-control", "max-age=60, s-maxage=600")]);
    assert_eq!(p.time_to_live(at(0)), Duration::from_secs(600));
}

#[test]
fn a_named_lifetime_runs_out() {
    let p = policy(&[("cache-control", "max-age=600")]);
    assert_eq!(p.time_to_live(at(100)), Duration::from_secs(500));
    assert!(!p.is_stale(at(599)));
    assert!(p.is_stale(at(601)));
}

#[test]
fn no_lifetime_named_is_a_tenth_of_the_last_modified_age_and_none_named() {
    // `at(0)`, and ten days before it.
    let response = headers(&[
        ("date", "Fri, 15 Jan 2027 08:00:00 GMT"),
        ("last-modified", "Tue, 05 Jan 2027 08:00:00 GMT"),
    ]);
    let none = HeaderMap::new();
    let came = at(0);
    let guessed = Policy::of(&get(&none), 200, &response, came).unwrap();
    let ttl = guessed.time_to_live(came).as_secs_f64();
    assert!((ttl - DAY.as_secs_f64()).abs() < 1.0, "{ttl}");
    let named = Policy::named(&get(&none), 200, &response, came).unwrap();
    assert_eq!(named.time_to_live(came), Duration::ZERO);
}

#[test]
fn immutable_adds_no_time_of_its_own() {
    let p = policy(&[("cache-control", "public, immutable")]);
    assert_eq!(p.time_to_live(at(0)), Duration::ZERO);
}

#[test]
fn a_fresh_response_is_given_with_its_age_and_without_how_it_came() {
    let p = policy(&[
        ("cache-control", "public, max-age=600"),
        ("content-type", "text/javascript"),
        ("content-encoding", "br"),
        ("content-length", "12"),
        ("set-cookie", "a=1"),
    ]);
    let none = HeaderMap::new();
    let given = p.serves(&get(&none), at(10)).expect("fresh");
    assert_eq!(given.get("age").unwrap(), "10");
    assert_eq!(given.get("content-type").unwrap(), "text/javascript");
    assert!(!given.contains_key("content-encoding"));
    assert!(!given.contains_key("content-length"));
    assert!(!given.contains_key("set-cookie"));
    assert!(p.serves(&get(&none), at(601)).is_none());
}

#[test]
fn a_request_asking_for_the_server_is_not_given() {
    let p = policy(&[("cache-control", "public, max-age=600")]);
    let no_cache = headers(&[("cache-control", "no-cache")]);
    assert!(p.serves(&get(&no_cache), at(1)).is_none());
    let pragma = headers(&[("pragma", "no-cache")]);
    assert!(p.serves(&get(&pragma), at(1)).is_none());
    let max_age = headers(&[("cache-control", "max-age=0")]);
    assert!(p.serves(&get(&max_age), at(1)).is_none());
}

#[test]
fn a_varied_header_must_match() {
    let kept_with = headers(&[("accept-language", "en")]);
    let response = headers(&[
        ("cache-control", "public, max-age=600"),
        ("vary", "Accept-Language"),
    ]);
    let p = Policy::of(&get(&kept_with), 200, &response, at(0)).unwrap();
    assert!(p.serves(&get(&kept_with), at(1)).is_some());
    let other = headers(&[("accept-language", "de")]);
    assert!(p.serves(&get(&other), at(1)).is_none());
}

#[test]
fn the_encoding_asked_for_and_the_cookies_are_not_what_a_body_varies_by() {
    let kept_with = headers(&[("accept-encoding", "gzip"), ("cookie", "a=1")]);
    let response = headers(&[
        ("cache-control", "public, max-age=600"),
        ("vary", "Accept-Encoding"),
    ]);
    let p = Policy::of(&get(&kept_with), 200, &response, at(0)).unwrap();
    let other = headers(&[("accept-encoding", "br, zstd"), ("cookie", "b=2")]);
    assert!(p.serves(&get(&other), at(1)).is_some());
}

#[test]
fn a_policy_comes_back_as_it_was_stored() {
    let p = policy(&[("cache-control", "public, max-age=600")]);
    let back = Policy::from_json(&p.to_json().unwrap()).expect("a policy");
    assert_eq!(back.time_to_live(at(100)), Duration::from_secs(500));
    let err = Policy::from_json(&serde_json::json!({"not": "a policy"})).unwrap_err();
    assert!(err.contains("does not decode"), "{err}");
}
