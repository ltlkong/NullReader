//! A map: rules and cases.

use nr_shared::model::{Reach, TaskSpec, TaskTypeSpec};
use nr_testing::site::PassThrough;
use uuid::Uuid;

use super::*;
use crate::services::addresses::Writing;
use crate::services::parent::sample::{collected, failed, parent};
use crate::services::site_walk::crawl::Patterns;
use crate::services::site_walk::sample::{LINKS, SITEMAP, map_of, rules};
use crate::services::site_walk::sitemaps::FileRead;

const START: &str = "https://example.com/docs/intro";

const WRITING: Writing<'static> = Writing {
    cleaner: &PassThrough,
    allow_private: false,
};

fn spec(request: MapSpec) -> TaskSpec {
    parent(Uuid::from_u128(1), START, TaskTypeSpec::Map(request))
}

fn request(spec: &TaskSpec) -> &MapSpec {
    match &spec.type_spec {
        TaskTypeSpec::Map(request) => request,
        _ => unreachable!(),
    }
}

fn asked(url: &str, purpose: Purpose) -> Asked {
    Asked {
        addr: WRITING.of(url).unwrap().addr,
        purpose,
        links: purpose == Purpose::Start,
    }
}

fn links(given: &[(&str, &str)]) -> Vec<LinkRead> {
    given
        .iter()
        .map(|&(url, text)| LinkRead {
            url: url.to_owned(),
            text: text.to_owned(),
            places: Vec::new(),
        })
        .collect()
}

fn listing(urls: &[&str]) -> FileEnd {
    FileEnd::Read(FileRead {
        sitemaps: Vec::new(),
        urls: urls.iter().map(|&url| url.to_owned()).collect(),
        robots: None,
    })
}

fn read_nothing() -> FileEnd {
    FileEnd::Read(FileRead::default())
}

fn listed(list: &MapList) -> Vec<(&str, Option<&str>)> {
    list.links
        .iter()
        .map(|one| (one.url.as_str(), one.title.as_deref()))
        .collect()
}

/// The map's start page collected, linking `to`.
fn take_start(map: &mut Map, rules: &Rules<'_>, to: &[(&str, &str)]) {
    let end = collected(Uuid::from_u128(10), START, None, &[LINKS]);
    map.take_start(rules, &asked(START, Purpose::Start), &end, &links(to))
        .unwrap();
}

#[test]
fn it_sends_its_sitemaps_and_its_start_page_together() {
    let spec = spec(map_of(100, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let (_, asks) = Map::begin(&rules, request(&spec)).unwrap();
    let urls: Vec<&str> = asks.iter().map(|ask| ask.addr.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://example.com/robots.txt",
            "https://example.com/sitemap.xml",
            START
        ]
    );
    assert_eq!(asks[0].formats, [SITEMAP]);
    assert_eq!(asks[2].formats, [LINKS]);
    let (_, only) = Map::begin(&rules, &map_of(100, SitemapUse::Only)).unwrap();
    assert_eq!(only.len(), 2);
    let (_, skip) = Map::begin(&rules, &map_of(100, SitemapUse::Skip)).unwrap();
    assert_eq!(skip.len(), 1);
}

#[test]
fn its_list_is_the_pages_links_then_the_sitemaps_addresses_it_does_not_link() {
    let spec = spec(MapSpec {
        reach: Reach {
            under: Some(START.to_owned()),
            include_subdomains: false,
            sitemap: SitemapUse::Include,
        },
        ..map_of(100, SitemapUse::Include)
    });
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut map, _) = Map::begin(&rules, request).unwrap();
    take_start(
        &mut map,
        &rules,
        &[
            ("https://example.com/", "Home"),
            ("https://example.com/docs/guide", "The guide"),
            ("https://example.com/docs/guide", "Again"),
            ("https://other.example/docs", "Elsewhere"),
            ("https://example.com/docs/api", ""),
        ],
    );
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/robots.txt", Purpose::File),
        read_nothing(),
    );
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/sitemap.xml", Purpose::File),
        listing(&[
            "https://example.com/docs/api",
            "https://example.com/docs/faq",
        ]),
    );
    let (asks, over) = map.next(&rules, request, 0);
    assert!(asks.is_empty());
    assert!(over);
    let Over::Delivered {
        delivered: Walked::List(list),
        words,
    } = map.close(&rules, request, None, 0)
    else {
        panic!("not delivered");
    };
    // Under the start address itself, which links nothing below itself.
    assert_eq!(
        list.widened_to.as_deref(),
        Some("https://example.com/docs/")
    );
    assert_eq!(
        listed(&list),
        [
            ("https://example.com/docs/guide", Some("The guide")),
            ("https://example.com/docs/api", None),
            ("https://example.com/docs/faq", None),
        ]
    );
    assert_eq!(list.url, START);
    assert_eq!(list.total, 3);
    assert!(!list.more);
    assert_eq!(
        words,
        "3 addresses listed; the scope was widened to https://example.com/docs/"
    );
}

#[test]
fn its_list_holds_the_search_and_is_cut_at_its_limit() {
    let spec = spec(MapSpec {
        search: Some("guide".to_owned()),
        ..map_of(2, SitemapUse::Skip)
    });
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut map, _) = Map::begin(&rules, request).unwrap();
    take_start(
        &mut map,
        &rules,
        &[
            ("https://example.com/docs/intro/a", "The Guide"),
            ("https://example.com/docs/intro/b", "Other"),
            ("https://example.com/docs/intro/guide-2", ""),
            ("https://example.com/docs/intro/guide-3", ""),
        ],
    );
    let Over::Delivered {
        delivered: Walked::List(list),
        words,
    } = map.close(&rules, request, None, 0)
    else {
        panic!("not delivered");
    };
    assert_eq!(
        listed(&list),
        [
            ("https://example.com/docs/intro/a", Some("The Guide")),
            ("https://example.com/docs/intro/guide-2", None),
        ]
    );
    assert!(list.more);
    assert_eq!(words, "2 addresses listed, and the site has more");
}

#[test]
fn with_its_start_page_failed_it_lists_the_sitemaps_addresses() {
    let spec = spec(map_of(100, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut map, _) = Map::begin(&rules, request).unwrap();
    let end = failed(Uuid::from_u128(10), START, "the site answered 500");
    map.take_start(&rules, &asked(START, Purpose::Start), &end, &[])
        .unwrap();
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/sitemap.xml", Purpose::File),
        listing(&["https://example.com/docs/intro", "https://example.com/blog"]),
    );
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/robots.txt", Purpose::File),
        read_nothing(),
    );
    let Over::Delivered {
        delivered: Walked::List(list),
        words,
    } = map.close(&rules, request, None, 0)
    else {
        panic!("not delivered");
    };
    assert_eq!(
        listed(&list),
        [
            ("https://example.com/docs/intro", None),
            ("https://example.com/blog", None),
        ]
    );
    assert_eq!(
        words,
        "2 addresses listed; the start page was not collected: the site answered 500"
    );
}

#[test]
fn a_start_page_that_replied_at_an_address_the_planner_does_not_write_is_not_collected() {
    let spec = spec(map_of(100, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut map, _) = Map::begin(&rules, request).unwrap();
    let end = collected(
        Uuid::from_u128(10),
        START,
        Some("http://127.0.0.1/docs/intro"),
        &[LINKS],
    );
    map.take_start(
        &rules,
        &asked(START, Purpose::Start),
        &end,
        &links(&[("https://example.com/docs/a", "A")]),
    )
    .unwrap();
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/sitemap.xml", Purpose::File),
        listing(&["https://example.com/docs/b"]),
    );
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/robots.txt", Purpose::File),
        read_nothing(),
    );
    let Over::Delivered {
        delivered: Walked::List(list),
        words,
    } = map.close(&rules, request, None, 0)
    else {
        panic!("not delivered");
    };
    assert_eq!(listed(&list), [("https://example.com/docs/b", None)]);
    assert_eq!(
        words,
        "1 addresses listed; the start page was not collected: it replied at \
         http://127.0.0.1/docs/intro, no address the planner writes"
    );
}

#[test]
fn it_fails_only_when_neither_source_gave_anything() {
    let spec = spec(map_of(100, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut map, _) = Map::begin(&rules, request).unwrap();
    let end = failed(Uuid::from_u128(10), START, "the site answered 500");
    map.take_start(&rules, &asked(START, Purpose::Start), &end, &[])
        .unwrap();
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/robots.txt", Purpose::File),
        read_nothing(),
    );
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/sitemap.xml", Purpose::File),
        FileEnd::Failed(Failure::new(FailureReason::HttpStatus, "404")),
    );
    let Over::Failed(failure) = map.close(&rules, request, None, 0) else {
        panic!("delivered");
    };
    assert_eq!(
        failure.message,
        "no address was found: the start page was not collected: the site answered 500; \
         no sitemap was found (https://example.com/robots.txt: names no sitemap; \
         https://example.com/sitemap.xml: 404)"
    );
    assert_eq!(failure.reason, FailureReason::HttpStatus);
}

#[test]
fn at_its_deadline_it_delivers_what_it_got_saying_the_site_has_more() {
    let spec = spec(map_of(100, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut map, _) = Map::begin(&rules, request).unwrap();
    take_start(
        &mut map,
        &rules,
        &[("https://example.com/docs/intro/a", "A")],
    );
    let cut = Cut {
        why: "its task's time ran out (600000 ms)".to_owned(),
        reason: FailureReason::Timeout,
    };
    let Over::Delivered {
        delivered: Walked::List(list),
        words,
    } = map.close(&rules, request, Some(&cut), 2)
    else {
        panic!("not delivered");
    };
    assert_eq!(list.total, 1);
    assert!(list.more);
    assert_eq!(
        words,
        "1 addresses listed, and the site has more; its task's time ran out (600000 ms), 2 pages still out"
    );
}

#[test]
fn at_its_deadline_with_nothing_found_it_fails() {
    let spec = spec(map_of(100, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let (map, _) = Map::begin(&rules, request(&spec)).unwrap();
    let cut = Cut {
        why: "its task's time ran out (600000 ms)".to_owned(),
        reason: FailureReason::Timeout,
    };
    let Over::Failed(failure) = map.close(&rules, request(&spec), Some(&cut), 3) else {
        panic!("delivered");
    };
    assert_eq!(
        failure.message,
        "no address was found: its task's time ran out (600000 ms)"
    );
    assert_eq!(failure.reason, FailureReason::Timeout);
}

#[test]
fn the_sitemaps_addresses_are_kept_to_its_limit_and_more_cut_the_list() {
    let spec = spec(map_of(2, SitemapUse::Only));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut map, _) = Map::begin(&rules, request).unwrap();
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/sitemap.xml", Purpose::File),
        listing(&[
            "https://example.com/docs/intro/1",
            "https://example.com/blog/1",
            "https://example.com/docs/intro/2",
            "https://example.com/docs/intro/3",
        ]),
    );
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/robots.txt", Purpose::File),
        read_nothing(),
    );
    let Over::Delivered {
        delivered: Walked::List(list),
        ..
    } = map.close(&rules, request, None, 0)
    else {
        panic!("not delivered");
    };
    // The site's whole host is its scope: the first two are kept.
    assert_eq!(
        listed(&list),
        [
            ("https://example.com/docs/intro/1", None),
            ("https://example.com/blog/1", None),
        ]
    );
    assert!(list.more);
}

#[test]
fn its_list_is_written_as_the_public_api_reads_it() {
    let list = MapList {
        url: START.to_owned(),
        widened_to: None,
        total: 1,
        more: false,
        links: vec![MapLink {
            url: "https://example.com/a".to_owned(),
            title: None,
        }],
    };
    let written: serde_json::Value = serde_json::to_value(&list).unwrap();
    assert_eq!(written["widened_to"], serde_json::Value::Null);
    let listed = written
        .as_object()
        .unwrap()
        .values()
        .find(|value| value.is_array());
    let first = &listed.unwrap()[0];
    assert_eq!(first.as_object().unwrap().len(), 1, "no title when none");
}

#[test]
fn what_it_asks_its_children_for_is_read_from_its_request() {
    assert_eq!(
        reads(&map_of(10, SitemapUse::Include)),
        Reads {
            links: true,
            files: true
        }
    );
    assert_eq!(
        reads(&map_of(10, SitemapUse::Only)),
        Reads {
            links: false,
            files: true
        }
    );
    assert_eq!(
        reads(&map_of(10, SitemapUse::Skip)),
        Reads {
            links: true,
            files: false
        }
    );
}

#[test]
fn it_asks_further_files_until_it_holds_its_limit_in_scope() {
    let spec = spec(MapSpec {
        reach: Reach {
            under: Some(START.to_owned()),
            include_subdomains: false,
            sitemap: SitemapUse::Include,
        },
        ..map_of(2, SitemapUse::Include)
    });
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut map, _) = Map::begin(&rules, request).unwrap();
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/robots.txt", Purpose::File),
        FileEnd::Read(FileRead {
            sitemaps: vec![
                "https://example.com/a.xml".to_owned(),
                "https://example.com/b.xml".to_owned(),
            ],
            urls: Vec::new(),
            robots: None,
        }),
    );
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/sitemap.xml", Purpose::File),
        read_nothing(),
    );
    let file_urls =
        |asks: &[Ask]| -> Vec<String> { asks.iter().map(|ask| ask.addr.url.clone()).collect() };
    let (asks, _) = map.next(&rules, request, 1);
    assert_eq!(file_urls(&asks), ["https://example.com/a.xml"]);
    // Before the start page settles the scope, the addresses on its host are kept, twice the limit.
    map.take_file(
        &rules,
        request,
        &asked("https://example.com/a.xml", Purpose::File),
        listing(&[
            "https://example.com/blog/1",
            "https://example.com/blog/2",
            "https://example.com/blog/3",
            "https://example.com/docs/intro/x",
        ]),
    );
    let (asks, _) = map.next(&rules, request, 1);
    assert!(asks.is_empty(), "it holds as many as it may: {asks:?}");
    // The start page links nothing: the scope stays the start address, and one address is in it.
    take_start(&mut map, &rules, &[]);
    let (asks, over) = map.next(&rules, request, 0);
    assert_eq!(
        file_urls(&asks),
        ["https://example.com/b.xml"],
        "one in scope, of a limit of 2"
    );
    assert!(!over);
}
