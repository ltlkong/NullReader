use nr_shared::model::{CountryChoice, UrlPlace};
use nr_shared::site::normalize;

use super::*;

/// The country of a request for `url` naming `named`, with the exits serving the markets of
/// `served`, the default US.
fn chosen(url: &str, named: Option<&str>, served: &[&str]) -> (String, CountryChoice) {
    let url = normalize(url, false, &nr_testing::site::PassThrough).unwrap();
    let (country, how) = choose(
        &url.host,
        &url.path,
        named.map(|n| Country::parse(n).unwrap()),
        |country| served.contains(&country.as_str()),
        Country::from_static("US"),
    );
    (country.to_string(), how)
}

fn by_url(place: UrlPlace, written: &str) -> CountryChoice {
    CountryChoice::Url {
        place,
        written: written.into(),
    }
}

#[test]
fn the_country_code_top_level_domain_when_its_market_is_served() {
    assert_eq!(
        chosen("https://shop.example.de/dp/1", None, &["US", "DE"]),
        ("DE".into(), by_url(UrlPlace::TopLevelDomain, "de"))
    );
    assert_eq!(
        chosen("https://shop.example.de/dp/1", None, &["US"]),
        ("US".into(), CountryChoice::Default),
        "no exit serves DE"
    );
}

#[test]
fn a_generic_domain_runs_in_the_default() {
    assert_eq!(
        chosen("https://shop.example.com/site/x", None, &["US", "CA"]),
        ("US".into(), CountryChoice::Default)
    );
    assert_eq!(
        chosen("https://shop.example.com/", None, &[]),
        ("US".into(), CountryChoice::Default),
        "the default whether served or not"
    );
}

#[test]
fn the_last_label_of_the_public_suffix_names_the_country() {
    assert_eq!(
        chosen("https://shop.example.co.uk/", None, &["US", "GB"]),
        ("GB".into(), by_url(UrlPlace::TopLevelDomain, "uk"))
    );
    assert_eq!(
        chosen("https://shop.example.com.au/", None, &["AU"]),
        ("AU".into(), by_url(UrlPlace::TopLevelDomain, "au"))
    );
}

#[test]
fn a_label_before_the_registrable_domain_left_to_right() {
    assert_eq!(
        chosen("https://en-ca.example.com/", None, &["US", "CA"]),
        ("CA".into(), by_url(UrlPlace::Subdomain, "en-ca"))
    );
    assert_eq!(
        chosen("https://de.fr.example.com/", None, &["FR", "DE"]),
        ("DE".into(), by_url(UrlPlace::Subdomain, "de")),
        "the leftmost first"
    );
    assert_eq!(
        chosen("https://www.ca.gov/", None, &["US", "CA"]),
        ("US".into(), CountryChoice::Default),
        "the registrable domain's own label is not read"
    );
}

#[test]
fn the_path_first_segment() {
    assert_eq!(
        chosen("https://example.com/de/produkte", None, &["US", "DE"]),
        ("DE".into(), by_url(UrlPlace::Path, "de"))
    );
    assert_eq!(
        chosen("https://example.com/fr_CA/", None, &["CA"]),
        ("CA".into(), by_url(UrlPlace::Path, "fr_CA"))
    );
    assert_eq!(
        chosen("https://example.com/shop/de/", None, &["DE"]),
        ("US".into(), CountryChoice::Default),
        "only the first segment"
    );
}

#[test]
fn the_first_sign_whose_market_is_served() {
    let url = "https://ca.shop.example.de/en-gb/";
    assert_eq!(
        chosen(url, None, &["DE", "CA", "GB"]),
        ("DE".into(), by_url(UrlPlace::TopLevelDomain, "de"))
    );
    assert_eq!(
        chosen(url, None, &["CA", "GB"]),
        ("CA".into(), by_url(UrlPlace::Subdomain, "ca"))
    );
    assert_eq!(
        chosen(url, None, &["GB"]),
        ("GB".into(), by_url(UrlPlace::Path, "en-gb"))
    );
}

#[test]
fn an_ip_host_shows_no_country() {
    for url in ["http://93.184.216.34/de/", "http://[2606:2800:220:1::]/de/"] {
        assert_eq!(
            chosen(url, None, &["US", "DE"]),
            ("US".into(), CountryChoice::Default),
            "{url}"
        );
    }
}

#[test]
fn a_named_country_is_kept_served_or_not() {
    assert_eq!(
        chosen("https://shop.example.de/", Some("JP"), &["US", "DE"]),
        ("JP".into(), CountryChoice::Named)
    );
}

#[test]
fn how_a_label_or_segment_is_read() {
    let read = |written: &str| country_of(written);
    assert_eq!(
        read("de").as_ref().map(Country::as_str),
        Some("DE"),
        "a region's code alone"
    );
    assert_eq!(
        read("UK").as_ref().map(Country::as_str),
        Some("GB"),
        "uk is GB"
    );
    assert_eq!(read("en-uk").as_ref().map(Country::as_str), Some("GB"));
    assert_eq!(read("en-CA").as_ref().map(Country::as_str), Some("CA"));
    assert_eq!(read("fr_ca").as_ref().map(Country::as_str), Some("CA"));
    assert_eq!(
        read("zh-Hant-TW").as_ref().map(Country::as_str),
        Some("TW"),
        "with a script"
    );
    for none in [
        "", "www", "shop", "en-", "us-en", "xx-ca", "zh-hant", "es-419", "en-ca-x", "eng-us",
    ] {
        assert_eq!(read(none), None, "{none:?}");
    }
}

#[test]
fn the_languages_are_in_order_once_each() {
    assert!(LANGUAGES.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(LANGUAGES.len(), 183, "ISO 639-1's codes");
    assert!(is_language("EN") && is_language("fr") && !is_language("us"));
}
