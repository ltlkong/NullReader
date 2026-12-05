use super::*;
use crate::site::{Drops, PassThrough, Refuses};

fn normalize(input: &str, allow_private: bool) -> Result<NormalizedUrl, UrlError> {
    super::normalize(input, allow_private, &PassThrough)
}

#[test]
fn canonicalizes() {
    let n = normalize("HTTP://Example.COM:80//a/./b/../c?b=2&a=1#frag", false).unwrap();
    assert_eq!(n.url, "http://example.com/a/c?a=1&b=2");
    assert_eq!(n.origin, "http://example.com");
    assert_eq!(n.query_keys, vec!["a", "b"]);
}

/// Cleaning is the cleaner's alone: what it removes is gone, nothing else is.
#[test]
fn the_given_cleaner_cleans() {
    let input = "https://example.com/path?track=1&utm_campaign=1";
    let n = super::normalize(input, false, &Drops("track")).unwrap();
    assert_eq!(n.url, "https://example.com/path?utm_campaign=1");
    assert_eq!(n.query_keys, vec!["utm_campaign"]);
    let n = super::normalize("https://example.com/path?track=1", false, &Drops("track")).unwrap();
    assert_eq!(n.url, "https://example.com/path", "an empty query goes");
    let kept = normalize(input, false).unwrap();
    assert_eq!(kept.url, "https://example.com/path?track=1&utm_campaign=1");
}

/// An address the cleaning rules refuse is refused, with their reason.
#[test]
fn a_url_the_rules_refuse_is_refused() {
    let refused = super::normalize(
        "https://tracker.example/c?x=1",
        false,
        &Refuses("tracker.example"),
    );
    assert_eq!(
        refused,
        Err(UrlError::Refused(Refused::Complete {
            provider: "tracker.example".into()
        }))
    );
    assert!(super::normalize("https://example.com/", false, &Refuses("tracker.example")).is_ok());
}

/// A URL with no scheme is refused, not given one.
#[test]
fn a_url_without_scheme_is_refused() {
    for input in [
        "example.com/path",
        "/path",
        "//example.com/a",
        "  example.com  ",
    ] {
        assert_eq!(normalize(input, false), Err(UrlError::NoScheme), "{input}");
    }
    assert_eq!(normalize("", false), Err(UrlError::NoScheme));
    assert!(matches!(
        normalize("http://", false),
        Err(UrlError::Invalid(_))
    ));
}

#[test]
fn identity_ignores_presentation() {
    let a = normalize("http://www.example.com/a/?b=2&a=1", false).unwrap();
    let b = normalize("https://example.com/a?a=1&b=2", false).unwrap();
    assert_ne!(a.url, b.url);
    assert_eq!(a.identity, b.identity);
}

/// Which parameters do not address a document is the cleaning rules' to say, not the identity
/// normalizer's.
#[test]
fn identity_drops_no_parameter_by_a_list_of_its_own() {
    let plain = normalize("https://example.com/a", false).unwrap();
    let tracked = normalize("https://example.com/a?utm_source=x&fbclid=1", false).unwrap();
    assert_ne!(plain.identity, tracked.identity);
}

/// A hash route's fragment (`#!…`, `#/…`) addresses a page and is kept, in the address and its
/// identity.
#[test]
fn a_hash_route_is_kept_and_any_other_fragment_dropped() {
    let bang = normalize("https://example.com/app#!/items/7", false).unwrap();
    assert_eq!(bang.url, "https://example.com/app#!/items/7");
    let slash = normalize("https://example.com/app/?b=1#/items/7", false).unwrap();
    assert_eq!(slash.url, "https://example.com/app/?b=1#/items/7");
    let other = normalize("https://example.com/app/?b=1#/items/8", false).unwrap();
    assert_ne!(slash.identity, other.identity, "two routes, two pages");
    let www = normalize("http://www.example.com/app/?b=1#/items/7", false).unwrap();
    assert_eq!(slash.identity, www.identity, "the route on one page");
    assert_ne!(bang.identity, slash.identity);
    let place = normalize("https://example.com/app/?b=1#top", false).unwrap();
    assert_eq!(place.url, "https://example.com/app/?b=1");
    let bare = normalize("https://example.com/app?b=1", false).unwrap();
    assert_eq!(place.identity, bare.identity, "a place in one document");
    assert_ne!(slash.identity, bare.identity);
}

#[test]
fn private_targets_are_the_hosts_only_this_network_reaches() {
    for url in [
        "http://127.0.0.1:8080/a",
        "http://10.0.0.7/",
        "http://192.168.1.1/",
        "http://169.254.169.254/",
        "http://[::1]/",
        "http://[fe80::1]/",
        "http://localhost:3000/",
        "http://nr-bench-origin:8080/",
        "https://printer.local/",
        "https://api.corp.internal/",
    ] {
        assert!(super::is_private_target(url), "{url}");
    }
    for url in ["https://example.com/", "http://8.8.8.8/", "not a url"] {
        assert!(!super::is_private_target(url), "{url}");
    }
}

#[test]
fn rejects_private_and_non_http() {
    assert!(matches!(
        normalize("http://127.0.0.1/", false),
        Err(UrlError::PrivateHost(_))
    ));
    assert!(matches!(
        normalize("http://10.1.2.3/", false),
        Err(UrlError::PrivateHost(_))
    ));
    assert!(matches!(
        normalize("http://localhost:8080/", false),
        Err(UrlError::PrivateHost(_))
    ));
    assert!(matches!(
        normalize("ftp://example.com/", false),
        Err(UrlError::Scheme(_))
    ));
    assert!(normalize("http://127.0.0.1/", true).is_ok());
}
