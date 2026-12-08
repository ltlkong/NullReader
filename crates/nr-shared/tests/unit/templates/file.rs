//! A page filed among its origin's templates.

use url::Url;
use url_templates::AddressShape;

use super::*;
use crate::templates::{MERGED_KEPT_MS, ONE_PAGE_KEPT_MS};

const DAY: u64 = 24 * 60 * 60 * 1_000;

/// When the tests start.
const NOW: u64 = 1_700_000_000_000;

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

/// The template of a page at `address` whose tag paths are `fingerprint`.
fn page(address: &str, fingerprint: Vec<u32>) -> Template {
    let shape = AddressShape::of(&Url::parse(address).unwrap());
    Template {
        segments: shape.segments.into_iter().map(Some).collect(),
        names: shape.names,
        fingerprint,
        pages: 1,
    }
}

fn thread(address: &str, seed: u32) -> Template {
    page(address, paths(1, 400, seed, 90))
}

fn listing(address: &str, seed: u32) -> Template {
    page(address, paths(2, 350, seed, 100))
}

/// An origin's templates as a store keeps them, each filing applied as it is written.
#[derive(Default)]
struct Origin {
    held: OriginTemplates,
}

impl Origin {
    fn file(&mut self, page: &Template, now_ms: u64) -> StoredTemplate {
        let filed = filed("https://a.example", &self.held, page, now_ms);
        self.held.apply(self.held.version + 1, &filed);
        filed
    }

    fn texts(&self) -> Vec<String> {
        let mut texts: Vec<String> = self
            .held
            .templates
            .iter()
            .map(|t| t.template.text())
            .collect();
        texts.sort();
        texts
    }
}

#[test]
fn a_page_by_itself_is_a_template_kept_a_day() {
    let mut forum = Origin::default();
    let one = forum.file(&listing("https://forum.example/r/webscraping/", 1), NOW);
    assert_eq!(one.template.text(), "/r/webscraping/");
    assert_eq!(one.forgotten_at_ms, NOW + ONE_PAGE_KEPT_MS);
    assert_eq!(ONE_PAGE_KEPT_MS, DAY);
    assert!(one.id.starts_with("tpl_"));

    let again = forum.file(
        &listing("https://forum.example/r/webscraping/", 2),
        NOW + 1_000,
    );
    assert_eq!(
        again.id, one.id,
        "the same page again goes into its template"
    );
    assert_eq!(again.template.pages, 2);
    assert_eq!(
        again.forgotten_at_ms,
        NOW + 1_000 + ONE_PAGE_KEPT_MS,
        "renewed, and still a template of one page: no wildcard"
    );
    assert_eq!(forum.texts(), ["/r/webscraping/"]);
}

#[test]
fn a_merged_template_is_kept_a_week_and_keeps_its_id() {
    let mut forum = Origin::default();
    let first = forum.file(
        &thread("https://forum.example/r/jobs/comments/1abc/a_title/", 1),
        NOW,
    );
    let merged = forum.file(
        &thread("https://forum.example/r/campus/comments/1abd/another/", 2),
        NOW + 1_000,
    );
    assert_eq!(merged.id, first.id, "what is learned under it stays");
    assert_eq!(merged.template.text(), "/r/{a}/comments/{b}/{c}/");
    assert_eq!(merged.forgotten_at_ms, NOW + 1_000 + MERGED_KEPT_MS);
    assert_eq!(MERGED_KEPT_MS, 7 * DAY);
    let renewed = forum.file(
        &thread("https://forum.example/r/jobsearch/comments/1abe/third/", 3),
        NOW + 2 * DAY,
    );
    assert_eq!(renewed.id, first.id);
    assert_eq!(
        renewed.forgotten_at_ms,
        NOW + 2 * DAY + MERGED_KEPT_MS,
        "renewed"
    );
    assert_eq!(renewed.template.pages, 3);
    assert_eq!(forum.texts(), ["/r/{a}/comments/{b}/{c}/"]);
}

#[test]
fn a_page_unlike_every_template_of_its_shape_is_added_by_itself() {
    let mut forum = Origin::default();
    forum.file(&listing("https://forum.example/r/rust/", 1), NOW);
    let other_kind = forum.file(&thread("https://forum.example/r/tokio/", 2), NOW);
    let other_shape = forum.file(&listing("https://forum.example/r/rust/top/", 3), NOW);
    assert_eq!(
        forum.texts(),
        ["/r/rust/", "/r/rust/top/", "/r/tokio/"],
        "neither merged"
    );
    assert_ne!(other_kind.id, other_shape.id);
}

#[test]
fn a_page_merges_into_the_most_alike_template_of_its_shape() {
    let mut site = Origin::default();
    let span = |from: u32, to: u32| (from..to).collect::<Vec<u32>>();
    // Two templates of one shape, 0.38 alike: neither merges with the other.
    let near = site.file(&page("https://a.example/p/1", span(0, 100)), NOW);
    let far = site.file(&page("https://a.example/q/1", span(45, 145)), NOW);
    assert_eq!(site.held.templates.len(), 2);
    // 0.67 alike to the first, 0.6 to the second.
    let filed = site.file(&page("https://a.example/r/1", span(20, 120)), NOW);
    assert_eq!(filed.id, near.id);
    assert_ne!(filed.id, far.id);
    assert_eq!(filed.template.text(), "/{a}/1");
    assert_eq!(
        filed.template.fingerprint,
        span(20, 120),
        "the newest page's"
    );
    assert_eq!(
        site.held.templates.len(),
        2,
        "two stored templates never merge"
    );
}

#[test]
fn a_template_whose_keep_ended_is_passed_over() {
    let mut site = Origin::default();
    let first = site.file(&page("https://a.example/p/1", paths(1, 100, 1, 10)), NOW);
    let later = NOW + ONE_PAGE_KEPT_MS;
    let filed = site.file(&page("https://a.example/p/2", paths(1, 100, 2, 10)), later);
    assert_ne!(filed.id, first.id, "the first is gone");
    assert_eq!(filed.template.pages, 1);
    assert_eq!(filed.forgotten_at_ms, later + ONE_PAGE_KEPT_MS);
}

#[test]
fn no_two_templates_of_an_origin_are_named_alike() {
    let mut forum = Origin::default();
    let address = "https://forum.example/r/webscraping/";
    let first = forum.file(&listing(address, 1), NOW);
    forum.file(&listing("https://forum.example/r/rust/", 2), NOW);
    // The merged template keeps the id of the first page.
    let unlike = forum.file(&thread(address, 3), NOW);
    assert_ne!(unlike.id, first.id);
    assert_eq!(forum.texts(), ["/r/webscraping/", "/r/{a}/"]);
}

#[test]
fn two_filers_of_one_page_at_one_version_name_it_alike() {
    let held = OriginTemplates::default();
    let one = filed(
        "https://a.example",
        &held,
        &thread("https://a.example/p/1/", 1),
        NOW,
    );
    let other = filed(
        "https://a.example",
        &held,
        &thread("https://a.example/p/1/", 1),
        NOW + 5,
    );
    assert_eq!(one.id, other.id);
}

#[test]
fn one_home_page_filed_on_two_origins_gets_two_ids() {
    let held = OriginTemplates::default();
    let one = filed(
        "https://a.example",
        &held,
        &thread("https://a.example/", 1),
        NOW,
    );
    let other = filed(
        "https://b.example",
        &held,
        &thread("https://b.example/", 1),
        NOW,
    );
    assert_eq!(one.template.text(), other.template.text());
    assert_ne!(one.id, other.id);
}
