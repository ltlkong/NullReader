//! A crawl's `include` and `exclude`.

use nr_shared::error::chain;
use url::Url;

use super::*;

fn patterns(include: &[&str], exclude: &[&str]) -> Patterns {
    let owned = |given: &[&str]| given.iter().map(|&one| one.to_owned()).collect::<Vec<_>>();
    Patterns::compile(&owned(include), &owned(exclude)).unwrap()
}

fn follows(patterns: &Patterns, address: &str) -> bool {
    patterns.follows(&Url::parse(address).unwrap())
}

#[test]
fn no_pattern_follows_every_address() {
    assert!(follows(
        &Patterns::default(),
        "https://example.com/anything?at=all"
    ));
}

#[test]
fn include_follows_only_what_one_of_them_matches_in_the_path_and_query() {
    let docs = patterns(&["^/docs/", "lang=en"], &[]);
    assert!(follows(&docs, "https://example.com/docs/guide"));
    assert!(follows(&docs, "https://example.com/blog?lang=en"));
    assert!(!follows(&docs, "https://example.com/blog/post"));
    // The host is no part of what is matched.
    assert!(!follows(
        &patterns(&["example"], &[]),
        "https://example.com/blog"
    ));
}

#[test]
fn exclude_wins_over_include() {
    let some = patterns(&["^/docs/"], &[r"\.pdf$"]);
    assert!(follows(&some, "https://example.com/docs/guide"));
    assert!(!follows(&some, "https://example.com/docs/guide.pdf"));
    assert!(!follows(
        &patterns(&[], &["/private"]),
        "https://example.com/a/private/b"
    ));
}

#[test]
fn patterns_match_unanchored() {
    assert!(follows(
        &patterns(&["guide"], &[]),
        "https://example.com/docs/guide/install"
    ));
}

#[test]
fn a_pattern_that_does_not_compile_says_which_and_why() {
    let err = Patterns::compile(&["^/docs/".to_owned()], &["^/a".to_owned(), "(".to_owned()])
        .unwrap_err();
    assert_eq!((err.field, err.index), ("exclude", 1));
    let said = chain(&err).to_string();
    assert!(said.starts_with("exclude[1] does not compile: "), "{said}");
}

#[test]
fn lookaround_and_backreferences_are_refused() {
    for pattern in ["^/(?!docs)", "(?<=a)b", r"(a)\1"] {
        assert!(
            Patterns::compile(&[pattern.to_owned()], &[]).is_err(),
            "{pattern}"
        );
    }
}
