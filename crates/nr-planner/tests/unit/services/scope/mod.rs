//! The scope of a crawl and a map, including scope widening.

use url::Url;

use super::*;

fn url(raw: &str) -> Url {
    Url::parse(raw).unwrap()
}

/// Whether `address` is below the scope `under` names.
fn below(address: &str, under: &str) -> bool {
    is_under(url(address).path(), path_of(&url(under)))
}

/// The scope of a request starting at `start`, on its own host.
fn on(start: &str, subdomains: bool) -> Scope {
    Scope::begin(&url(start), None, subdomains)
}

#[test]
fn under_keeps_the_address_and_what_is_below_it_by_whole_segments() {
    let under = "https://example.com/docs";
    assert!(below("https://example.com/docs", under));
    assert!(below("https://example.com/docs/guide", under));
    assert!(below("https://example.com/docs/api/keys", under));
    assert!(!below("https://example.com/blog/post", under));
    assert!(!below("https://example.com/docs-old", under));
}

#[test]
fn what_is_below_is_counted_from_the_address_itself() {
    let under = "https://react.example/reference/react";
    assert!(below(
        "https://react.example/reference/react/useState",
        under
    ));
    assert!(!below("https://react.example/reference/react-dom", under));
    assert!(!below("https://react.example/reference/rules", under));
}

#[test]
fn a_slash_at_the_end_is_one_scope_and_a_root_holds_every_address() {
    assert_eq!(
        path_of(&url("https://example.com/docs/")),
        path_of(&url("https://example.com/docs"))
    );
    assert!(below(
        "https://example.com/anything/at/all",
        "https://example.com/"
    ));
}

#[test]
fn the_host_is_the_start_host_with_or_without_www_and_below_it_with_subdomains() {
    assert!(on("https://example.com/", false).is_on_host(&url("https://www.example.com/a")));
    assert!(on("https://www.example.com/", false).is_on_host(&url("https://example.com/a")));
    assert!(!on("https://example.com/", false).is_on_host(&url("https://docs.example.com/a")));
    assert!(on("https://example.com/", true).is_on_host(&url("https://docs.example.com/a")));
    assert!(!on("https://blog.example.com/", true).is_on_host(&url("https://example.com/a")));
    assert!(!on("https://example.com/", true).is_on_host(&url("https://notexample.com/a")));
}

#[test]
fn under_is_the_start_address_or_a_level_above_it() {
    let start = url("https://example.com/docs/guide/install");
    assert_eq!(problem(&start, &start), None);
    assert_eq!(problem(&start, &url("https://example.com/docs")), None);
    assert_eq!(problem(&start, &url("https://www.example.com/")), None);
    for refused in [
        "https://example.com/blog",
        "https://example.com/docs/guide/install/linux",
        "https://other.example/docs",
    ] {
        let why = problem(&start, &url(refused)).unwrap();
        assert!(
            why.contains("the start address itself or a level above it"),
            "{why}"
        );
    }
}

#[test]
fn a_refused_under_lists_the_levels_it_may_be() {
    let why = problem(
        &url("https://example.com/docs/intro"),
        &url("https://example.com/blog"),
    )
    .unwrap();
    assert!(
        why.ends_with(
            "https://example.com/docs/intro, https://example.com/docs, https://example.com/)"
        ),
        "{why}"
    );
}

#[test]
fn a_first_page_beside_its_other_pages_widens_to_the_directory_above() {
    let start = url("https://docs.example.com/introduction");
    let links = [
        url("https://docs.example.com/quickstart"),
        url("https://docs.example.com/api/keys"),
        start.clone(),
    ];
    assert_eq!(
        widened(&start, &links.iter().collect::<Vec<_>>()).as_deref(),
        Some("")
    );
}

#[test]
fn a_wiki_page_widens_to_its_articles_directory_no_further() {
    let start = url("https://wiki.example.com/wiki/Main_Page");
    let links = [
        url("https://wiki.example.com/wiki/Physics"),
        url("https://wiki.example.com/w/index.php?title=Special:Search"),
    ];
    assert_eq!(
        widened(&start, &links.iter().collect::<Vec<_>>()).as_deref(),
        Some("/wiki")
    );
}

#[test]
fn a_file_in_a_directory_widens_to_the_directory() {
    let start = url("https://example.com/tutorial/index.html");
    let links = [
        url("https://example.com/tutorial/step-2.html"),
        url("https://example.com/about"),
    ];
    assert_eq!(
        widened(&start, &links.iter().collect::<Vec<_>>()).as_deref(),
        Some("/tutorial")
    );
}

#[test]
fn a_page_linking_below_itself_or_nowhere_is_not_widened() {
    let start = url("https://react.example/reference/react");
    let below = [
        url("https://react.example/reference/react/useState"),
        url("https://react.example/blog"),
    ];
    assert_eq!(widened(&start, &below.iter().collect::<Vec<_>>()), None);
    assert_eq!(widened(&start, &[]), None);
    let itself = [
        start.clone(),
        url("https://react.example/reference/react#hooks"),
    ];
    assert_eq!(widened(&start, &itself.iter().collect::<Vec<_>>()), None);
}

#[test]
fn the_start_page_settles_the_scope_once_at_the_host_it_replied_at() {
    let start = url("https://example.com/tutorial/index.html");
    let mut scope = Scope::begin(&start, Some(&start), false);
    assert!(scope.may_widen);
    let landed = url("https://www.example.com/tutorial/index.html");
    let links = [url("https://www.example.com/tutorial/step-2.html")];
    scope.settle(&start, &landed, links.iter());
    assert_eq!(scope.host, "www.example.com");
    assert_eq!(scope.path, "/tutorial");
    assert_eq!(
        scope.widened_to.as_deref(),
        Some("https://www.example.com/tutorial/")
    );
    assert!(!scope.may_widen);
    assert!(scope.is_in(&url("https://example.com/tutorial/step-3.html")));
    assert!(!scope.is_in(&url("https://example.com/about")));
    // Settled: nothing widens it again.
    scope.settle(&start, &landed, [url("https://example.com/")].iter());
    assert_eq!(scope.path, "/tutorial");
}

#[test]
fn a_scope_under_a_level_above_the_start_or_at_the_root_never_widens() {
    let start = url("https://example.com/docs/intro");
    assert!(!Scope::begin(&start, Some(&url("https://example.com/docs")), false).may_widen);
    assert!(!Scope::begin(&start, None, false).may_widen);
    let root = url("https://example.com/");
    assert!(!Scope::begin(&root, Some(&root), false).may_widen);
}

#[test]
fn a_scope_left_stays_as_written() {
    let start = url("https://example.com/docs/intro");
    let mut scope = Scope::begin(&start, Some(&start), false);
    scope.leave();
    scope.settle(
        &start,
        &start,
        [url("https://example.com/docs/other")].iter(),
    );
    assert_eq!(scope.path, "/docs/intro");
    assert_eq!(scope.widened_to, None);
}
