//! A page's template, templates merged, and the template an address is
//! under: a forum's threads and listings, Google's search, GitHub's
//! repositories.

#![allow(clippy::unwrap_used, reason = "a test: a failed unwrap fails it")]

use std::borrow::Borrow;

use crate::{AddressShape, SIMILARITY, Template, match_of, merge, of_page, similarity, text_of};
use doc_markdown::{ParseOptions, ParsedPage};
use url::Url;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

/// A page's tag paths: `shared` of its kind's (from `kind`) and `own` paths of its own (from
/// `seed`).
fn paths(kind: u32, shared: u32, seed: u32, own: u32) -> Vec<u32> {
    let mut paths: Vec<u32> = (0..shared)
        .map(|n| kind * 1_000_000 + n)
        .chain((0..own).map(|n| 900_000_000 + seed * 10_000 + n))
        .collect();
    paths.sort_unstable();
    paths
}

/// The template of a page at `address` whose tag paths are `fingerprint`, as `of_page` makes it.
fn page(address: &str, fingerprint: Vec<u32>) -> Template {
    let shape = AddressShape::of(&url(address));
    Template {
        segments: shape.segments.into_iter().map(Some).collect(),
        names: shape.names,
        fingerprint,
        pages: 1,
    }
}

/// A forum's thread pages and listing pages, shaped as their pages were.
fn thread(address: &str, seed: u32, own: u32) -> Template {
    page(address, paths(1, 400, seed, own))
}

fn listing(address: &str, seed: u32, own: u32) -> Template {
    page(address, paths(2, 350, seed, own))
}

fn template(segments: &[Option<&str>], names: &[&str]) -> Template {
    Template {
        segments: segments.iter().map(|s| s.map(str::to_owned)).collect(),
        names: names.iter().map(|n| (*n).to_owned()).collect(),
        fingerprint: Vec::new(),
        pages: 1,
    }
}

#[test]
fn a_pages_template_is_its_address_literal_with_its_tag_paths() {
    let address = url("https://forum.example/r/rust/comments/1a/one/?sort=new&t=1#top");
    let page = ParsedPage::parse(
        "<body><main><h1>One</h1><section><article><p>a comment</p></article></section></main></body>",
        Some(&address),
        &ParseOptions::default(),
    )
    .unwrap();
    let own = of_page(&page).unwrap();
    assert_eq!(own.text(), "/r/rust/comments/1a/one/?sort={a}&t={b}");
    assert_eq!(own.fixed(), 6);
    assert!(!own.has_wildcard(), "a query's values are no segment");
    assert_eq!(own.names, ["sort", "t"]);
    assert_eq!(own.pages, 1);
    assert_eq!(own.fingerprint, page_reading::tag_paths(&page));
    assert!(!own.fingerprint.is_empty());
}

#[test]
fn jaccard_of_sorted_paths() {
    assert!((similarity(&[1, 2, 3], &[2, 3, 4]) - 0.5).abs() < 1e-9);
    assert!((similarity(&[], &[]) - 1.0).abs() < 1e-9);
    assert!(similarity(&[1], &[2]).abs() < 1e-9);
}

#[test]
fn threads_of_two_boards_merge_their_differing_segments_into_wildcards() {
    let one = thread(
        "https://forum.example/r/jobs/comments/1abc/a_title/",
        1,
        163,
    );
    let other = thread(
        "https://forum.example/r/campus/comments/1abd/another/",
        2,
        66,
    );
    let merged = merge(&one, &other).expect("alike pages of one shape");
    assert_eq!(merged.text(), "/r/{a}/comments/{b}/{c}/");
    assert!(merged.has_wildcard());
    assert_eq!(merged.pages, 2);
    assert_eq!(merged.fingerprint, other.fingerprint, "the newer page's");
}

#[test]
fn pages_of_two_shapes_never_merge() {
    let thread_page = thread("https://forum.example/r/rust/comments/1a/one/", 1, 90);
    let shorter = thread("https://forum.example/r/rust/comments/1a/", 2, 90);
    assert_eq!(merge(&thread_page, &shorter), None, "a segment fewer");
    let search = |address| page(address, paths(3, 600, 1, 150));
    assert_eq!(
        merge(
            &search("https://www.google.com/search?q=rust"),
            &search("https://www.google.com/search?q=tokio&hl=en")
        ),
        None,
        "another query's names"
    );
    let merged = merge(
        &search("https://www.google.com/search?q=rust"),
        &search("https://www.google.com/search?q=tokio"),
    )
    .expect("the same names");
    assert_eq!(merged.text(), "/search?q={a}");
}

#[test]
fn pages_of_two_kinds_never_merge() {
    let a_thread = thread("https://forum.example/r/rust/", 1, 163);
    let a_listing = listing("https://forum.example/r/tokio/", 2, 158);
    assert!(similarity(&a_thread.fingerprint, &a_listing.fingerprint) < SIMILARITY);
    assert_eq!(merge(&a_thread, &a_listing), None);
    assert_eq!(merge(&a_listing, &a_thread), None);
}

#[test]
fn fingerprints_merge_from_exactly_the_threshold() {
    // 2 of 4 paths shared: 0.5.
    let one = page("https://a.example/p/1", vec![1, 2, 3]);
    let other = page("https://a.example/p/2", vec![2, 3, 4]);
    assert!(merge(&one, &other).is_some());
    // 1 of 3 shared.
    let apart = page("https://a.example/p/3", vec![3, 5]);
    assert_eq!(merge(&other, &apart), None);
}

#[test]
fn templates_fold_pairwise_and_keep_the_newest_pages_fingerprint() {
    let repository = |address, seed| page(address, paths(5, 500, seed, 120));
    let t1 = repository("https://github.com/rust-lang/rust", 1);
    let t2 = repository("https://github.com/rust-lang/cargo", 2);
    let t3 = repository("https://github.com/tokio-rs/tokio", 3);
    let two = merge(&t1, &t2).unwrap();
    assert_eq!(two.text(), "/rust-lang/{a}");
    let three = merge(&two, &t3).unwrap();
    assert_eq!(three.text(), "/{a}/{b}");
    assert_eq!(three.pages, 3);
    assert_eq!(three.fingerprint, t3.fingerprint);
    assert_eq!(
        merge(&three, &repository("https://github.com/serde-rs/serde", 4))
            .unwrap()
            .text(),
        "/{a}/{b}",
        "a wildcard stays one"
    );
}

#[test]
fn a_page_merged_at_its_own_address_holds_no_wildcard() {
    let first = listing("https://forum.example/r/webscraping/", 1, 158);
    let again = listing("https://forum.example/r/webscraping/", 2, 54);
    let merged = merge(&first, &again).unwrap();
    assert_eq!(merged.text(), "/r/webscraping/");
    assert!(!merged.has_wildcard());
    assert_eq!(merged.pages, 2);
}

#[test]
fn an_address_is_its_paths_segments_and_its_querys_names() {
    let shape = AddressShape::of(&url("https://a.example/r/rust/?sort=new&t=1&sort=old#top"));
    assert_eq!(shape.segments, ["r", "rust", ""]);
    assert_eq!(shape.names, ["sort", "t"], "sorted, each once");
    assert_eq!(shape.text(), "/{a}/{b}/{c}?sort={d}&t={e}");
    assert_eq!(AddressShape::of(&url("https://a.example")).segments, [""]);
}

#[test]
fn a_templates_text_names_its_wildcards_in_order_and_encodes_its_fixed_segments() {
    let segments: Vec<Option<String>> = vec![Some("{x} y".into()), None];
    assert_eq!(text_of(&segments, &["k".into()]), "/%7Bx%7D%20y/{a}?k={b}");
    let address = url("https://example.com/caf%C3%A9/%7Bx%7D?na%20me=1");
    let shape = AddressShape::of(&address);
    let fixed: Vec<Option<String>> = shape.segments.into_iter().map(Some).collect();
    assert_eq!(
        text_of(&fixed, &shape.names),
        "/caf%C3%A9/%7Bx%7D?na%20me={a}",
        "a segment its address encoded is encoded once"
    );
    let many = vec![None; 28];
    assert!(text_of(&many, &[]).ends_with("/{z}/{aa}/{ab}"));
}

#[test]
fn an_address_matches_a_template_of_its_shape_whose_fixed_segments_it_has() {
    let threads = template(
        &[Some("r"), None, Some("comments"), None, None, Some("")],
        &[],
    );
    let at = |text: &str| match_of([&threads], &url(text)).is_some();
    assert!(at("https://forum.example/r/rust/comments/1ab/title/"));
    assert!(
        !at("https://forum.example/r/rust/comments/1ab/title"),
        "a segment fewer"
    );
    assert!(!at("https://forum.example/u/rust/comments/1ab/title/"));
    assert!(
        !at("https://forum.example/r/rust/comments/1ab/title/?x=1"),
        "another query"
    );
}

#[test]
fn of_several_templates_an_address_matches_the_most_specific_one() {
    let wide = template(&[None, None], &[]);
    let narrow = template(&[Some("r"), None], &[]);
    let other_narrow = template(&[None, Some("rust")], &[]);
    let templates = [wide.clone(), other_narrow.clone(), narrow.clone()];
    assert_eq!(
        match_of(&templates, &url("https://a.example/r/rust")),
        Some(&narrow),
        "as specific as another, and first by text"
    );
    assert_eq!(
        match_of(&templates, &url("https://a.example/u/go")),
        Some(&wide)
    );
    assert_eq!(match_of(&templates, &url("https://a.example/u")), None);
}

/// A caller's own record of a template, with a name of its own.
#[derive(Debug, PartialEq)]
struct Named {
    name: &'static str,
    template: Template,
}

impl Borrow<Template> for Named {
    fn borrow(&self) -> &Template {
        &self.template
    }
}

#[test]
fn a_callers_records_are_matched_and_what_it_leaves_out_never_is() {
    let records = [
        Named {
            name: "narrow, gone",
            template: template(&[Some("r"), None], &[]),
        },
        Named {
            name: "wide",
            template: template(&[None, None], &[]),
        },
    ];
    let address = url("https://a.example/r/rust");
    assert_eq!(
        match_of(&records, &address).map(|record| record.name),
        Some("narrow, gone")
    );
    let left = records
        .iter()
        .filter(|record| record.name != "narrow, gone");
    assert_eq!(
        match_of(left, &address).map(|record| record.name),
        Some("wide")
    );
}
