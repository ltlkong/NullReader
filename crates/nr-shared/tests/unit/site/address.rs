use super::*;

#[test]
fn a_place_on_a_page_is_the_page_but_a_hash_route_is_a_page_of_its_own() {
    let page = |url: &str| String::from(page_address(Url::parse(url).unwrap()));
    assert_eq!(
        page("https://s.example/item#reviews"),
        "https://s.example/item"
    );
    assert_eq!(page("https://s.example/item#"), "https://s.example/item");
    for routed in [
        "https://s.example/#/deals",
        "https://s.example/#!deals",
        "https://s.example/#!/deals",
    ] {
        assert_eq!(page(routed), routed);
    }
}

#[test]
fn a_hash_route_starts_with_a_bang_or_a_slash() {
    assert!(is_hash_route("!deals"));
    assert!(is_hash_route("/deals"));
    assert!(!is_hash_route("deals"));
    assert!(!is_hash_route(""));
}

#[test]
fn one_leading_www_is_taken_off_a_host() {
    assert_eq!(bare_host("www.example.com"), "example.com");
    assert_eq!(bare_host("www.www.example.com"), "www.example.com");
    assert_eq!(bare_host("wwwexample.com"), "wwwexample.com");
    assert_eq!(bare_host(""), "");
}

#[test]
fn a_request_address_drops_every_fragment_a_hash_route_too() {
    let asked = |url: &str| String::from(request_address(Url::parse(url).unwrap()));
    assert_eq!(
        asked("https://s.example/item#reviews"),
        "https://s.example/item"
    );
    assert_eq!(asked("https://s.example/#/deals"), "https://s.example/");
}

#[test]
fn a_host_is_on_its_domain_or_under_it_by_whole_labels() {
    assert!(is_on_or_under("example.com", "example.com"));
    assert!(is_on_or_under("docs.example.com", "example.com"));
    assert!(!is_on_or_under("badexample.com", "example.com"));
    assert!(is_below("docs.example.com", "example.com"));
    assert!(!is_below("example.com", "example.com"));
}
