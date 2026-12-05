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
