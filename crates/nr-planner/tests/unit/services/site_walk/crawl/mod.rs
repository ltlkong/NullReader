//! A crawl: rules and cases.

use nr_shared::model::{Blame, FailureReason, TaskSpec, TaskTypeSpec};
use nr_testing::site::PassThrough;
use uuid::Uuid;

use super::*;
use crate::services::addresses::Writing;
use crate::services::parent::sample::{T0, TEXT, collected, failed, parent};
use crate::services::site_walk::crawl::Patterns;
use crate::services::site_walk::running::Purpose;
use crate::services::site_walk::sample::{LINKS, SITEMAP, crawl_of, keeping_robots, rules};
use crate::services::site_walk::sitemaps::FileRead;

const START: &str = "https://example.com/";

fn spec(request: CrawlSpec) -> TaskSpec {
    parent(Uuid::from_u128(1), START, TaskTypeSpec::Crawl(request))
}

fn request(spec: &TaskSpec) -> &CrawlSpec {
    match &spec.type_spec {
        TaskTypeSpec::Crawl(request) => request,
        _ => unreachable!(),
    }
}

const WRITING: Writing<'static> = Writing {
    cleaner: &PassThrough,
    allow_private: false,
};

fn asked(url: &str, purpose: Purpose) -> Asked {
    Asked {
        addr: WRITING.of(url).unwrap().addr,
        purpose,
        links: true,
    }
}

fn links(urls: &[&str]) -> Vec<LinkRead> {
    urls.iter()
        .map(|&url| LinkRead {
            url: url.to_owned(),
            text: String::new(),
            places: Vec::new(),
        })
        .collect()
}

fn urls(asks: &[Ask]) -> Vec<&str> {
    asks.iter().map(|ask| ask.addr.url.as_str()).collect()
}

/// The crawl with its start page collected, linking `to`.
fn started(rules: &Rules<'_>, request: &CrawlSpec, to: &[&str]) -> Crawl {
    let (mut crawl, _) = Crawl::begin(rules, request, rules.start().unwrap()).unwrap();
    let end = collected(Uuid::from_u128(10), START, None, &[TEXT, LINKS]);
    let failed = crawl
        .take_page(
            rules,
            request,
            &asked(START, Purpose::Start),
            &end,
            &links(to),
        )
        .unwrap();
    assert_eq!(failed, None);
    crawl
}

#[test]
fn it_begins_with_its_start_page_alone_asked_for_its_links_besides() {
    let spec = spec(crawl_of(10, 2, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let (_, asks) = Crawl::begin(&rules, request(&spec), rules.start().unwrap()).unwrap();
    assert_eq!(urls(&asks), [START]);
    assert_eq!(asks[0].purpose, Purpose::Start);
    assert_eq!(asks[0].formats, [TEXT, LINKS]);
}

#[test]
fn a_crawl_of_its_start_alone_reads_no_links() {
    let spec = spec(crawl_of(1, 0, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let (_, asks) = Crawl::begin(&rules, request(&spec), rules.start().unwrap()).unwrap();
    assert_eq!(asks[0].formats, [TEXT]);
}

#[test]
fn with_sitemaps_only_the_sitemaps_go_out_first_beside_the_start() {
    let spec = spec(crawl_of(10, 2, SitemapUse::Only));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let (_, asks) = Crawl::begin(&rules, request(&spec), rules.start().unwrap()).unwrap();
    assert_eq!(
        urls(&asks),
        [
            "https://example.com/robots.txt",
            "https://example.com/sitemap.xml",
            START
        ]
    );
    assert_eq!(asks[0].formats, [SITEMAP]);
    // A start at its host's root cannot widen: its links are not read.
    assert_eq!(asks[2].formats, [TEXT]);
}

#[test]
fn the_pages_it_links_go_out_to_the_limit_in_the_frontiers_order() {
    let spec = spec(crawl_of(3, 2, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = started(
        &rules,
        request,
        &[
            "https://example.com/a",
            "https://example.com/b",
            "https://other.example/x",
            "https://example.com/c",
        ],
    );
    let (asks, over) = crawl.next(&rules, request, 0);
    assert!(!over);
    // Enough addresses for its limit: no sitemap is read.
    assert_eq!(
        urls(&asks),
        ["https://example.com/a", "https://example.com/b"]
    );
    assert_eq!(asks[0].purpose, Purpose::Page(1));
    assert_eq!(asks[0].formats, [TEXT, LINKS]);
    // Nothing more while two pages are out.
    let (asks, over) = crawl.next(&rules, request, 2);
    assert!(asks.is_empty());
    assert!(!over);
}

#[test]
fn its_result_holds_the_pages_artifacts_of_the_requests_formats_alone() {
    let spec = spec(crawl_of(3, 2, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let crawl = started(&rules, request(&spec), &[]);
    let Over::Delivered {
        delivered: Walked::Pages(pages),
        ..
    } = crawl.close(request(&spec), None, 0)
    else {
        panic!("not delivered");
    };
    assert_eq!(pages.len(), 1);
    let formats: Vec<_> = pages[0]
        .artifacts
        .iter()
        .map(|a| a.format.clone())
        .collect();
    assert_eq!(formats, [TEXT]);
}

#[test]
fn a_footers_links_go_after_the_pages_links_and_the_sitemaps() {
    let spec = spec(crawl_of(10, 2, SitemapUse::Skip));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut crawl, _) = Crawl::begin(&rules, request, rules.start().unwrap()).unwrap();
    let end = collected(Uuid::from_u128(10), START, None, &[TEXT, LINKS]);
    let read = vec![
        LinkRead {
            url: "https://example.com/terms".to_owned(),
            text: String::new(),
            places: vec!["footer".to_owned()],
        },
        LinkRead {
            url: "https://example.com/guide".to_owned(),
            text: String::new(),
            places: vec!["content".to_owned()],
        },
        // Linked from the footer and the navigation: no footer's link.
        LinkRead {
            url: "https://example.com/about".to_owned(),
            text: String::new(),
            places: vec!["footer".to_owned()],
        },
        LinkRead {
            url: "https://example.com/about".to_owned(),
            text: String::new(),
            places: vec!["navigation".to_owned()],
        },
    ];
    crawl
        .take_page(&rules, request, &asked(START, Purpose::Start), &end, &read)
        .unwrap();
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(
        urls(&asks),
        [
            "https://example.com/guide",
            "https://example.com/about",
            "https://example.com/terms"
        ]
    );
}

#[test]
fn a_start_page_with_few_links_reads_the_sitemaps_files_first() {
    let spec = spec(crawl_of(3, 2, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = started(&rules, request, &["https://example.com/a"]);
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(
        urls(&asks),
        [
            "https://example.com/robots.txt",
            "https://example.com/sitemap.xml",
            "https://example.com/a"
        ]
    );
    assert_eq!(asks[0].purpose, Purpose::File);
    // The sitemap's addresses come a level from the start, after a page's links and before a
    // footer's.
    crawl.take_file(
        &rules,
        request,
        &asked("https://example.com/sitemap.xml", Purpose::File),
        FileEnd::Read(FileRead {
            sitemaps: Vec::new(),
            urls: vec![
                "https://example.com/s1".to_owned(),
                "https://example.com/a".to_owned(),
            ],
            robots: None,
        }),
        &mut Vec::new(),
    );
    // robots.txt is still out, page a too: one place is left of the limit.
    let (asks, over) = crawl.next(&rules, request, 2);
    assert!(!over);
    assert_eq!(urls(&asks), ["https://example.com/s1"]);
    assert_eq!(asks[0].purpose, Purpose::Page(1));
}

#[test]
fn a_page_that_replied_where_one_was_collected_is_that_page_again() {
    let spec = spec(crawl_of(3, 2, SitemapUse::Skip));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = started(&rules, request, &["https://example.com/home"]);
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), ["https://example.com/home"]);
    let end = collected(
        Uuid::from_u128(11),
        "https://example.com/home",
        Some(START),
        &[TEXT, LINKS],
    );
    crawl
        .take_page(
            &rules,
            request,
            &asked("https://example.com/home", Purpose::Page(1)),
            &end,
            &links(&[]),
        )
        .unwrap();
    let (asks, over) = crawl.next(&rules, request, 0);
    assert!(asks.is_empty());
    assert!(over);
    let Over::Delivered {
        delivered: Walked::Pages(pages),
        words,
    } = crawl.close(request, None, 0)
    else {
        panic!("not delivered");
    };
    assert_eq!(pages.len(), 1);
    assert_eq!(
        words,
        "1 pages collected, 0 failed; stopped: no address is left to follow within 2 links of the start"
    );
}

#[test]
fn a_start_page_that_failed_fails_the_crawl_with_its_reason_and_blame() {
    let spec = spec(crawl_of(3, 2, SitemapUse::Include));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut crawl, _) = Crawl::begin(&rules, request, rules.start().unwrap()).unwrap();
    let end = failed(Uuid::from_u128(10), START, "the site answered 500");
    let failure = crawl
        .take_page(&rules, request, &asked(START, Purpose::Start), &end, &[])
        .unwrap()
        .unwrap();
    assert_eq!(
        failure.message,
        "the start page was not collected: the site answered 500"
    );
    assert_eq!(failure.reason, FailureReason::HttpStatus);
    assert_eq!(failure.blame(), Blame::Site);
}

#[test]
fn it_stops_at_its_limit_saying_what_it_did_not_follow() {
    let spec = spec(crawl_of(2, 2, SitemapUse::Skip));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = started(
        &rules,
        request,
        &[
            "https://example.com/a",
            "https://example.com/b",
            "https://example.com/c",
        ],
    );
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), ["https://example.com/a"]);
    let end = collected(
        Uuid::from_u128(11),
        "https://example.com/a",
        None,
        &[TEXT, LINKS],
    );
    crawl
        .take_page(
            &rules,
            request,
            &asked("https://example.com/a", Purpose::Page(1)),
            &end,
            &links(&[]),
        )
        .unwrap();
    let (asks, over) = crawl.next(&rules, request, 0);
    assert!(asks.is_empty());
    assert!(over);
    let Over::Delivered { words, .. } = crawl.close(request, None, 0) else {
        panic!("not delivered");
    };
    assert_eq!(
        words,
        "2 pages collected, 0 failed; stopped: its limit of 2 pages; 2 addresses found were not followed"
    );
}

#[test]
fn as_many_pages_failed_as_its_limit_stop_it() {
    let spec = spec(crawl_of(2, 2, SitemapUse::Skip));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = started(
        &rules,
        request,
        &[
            "https://example.com/a",
            "https://example.com/b",
            "https://example.com/c",
        ],
    );
    for (n, page) in ["https://example.com/a", "https://example.com/b"]
        .into_iter()
        .enumerate()
    {
        let (asks, _) = crawl.next(&rules, request, 0);
        assert_eq!(urls(&asks), [page]);
        let end = failed(Uuid::from_u128(11 + n as u128), page, "gone");
        crawl
            .take_page(&rules, request, &asked(page, Purpose::Page(1)), &end, &[])
            .unwrap();
    }
    let (asks, over) = crawl.next(&rules, request, 0);
    assert!(asks.is_empty());
    assert!(over);
    let Over::Delivered { words, .. } = crawl.close(request, None, 0) else {
        panic!("not delivered");
    };
    assert_eq!(
        words,
        "1 pages collected, 2 failed; stopped: 2 pages failed, as many as its limit; \
         1 addresses found were not followed"
    );
}

#[test]
fn the_patterns_choose_what_is_followed_the_start_always_collected() {
    let spec = spec(CrawlSpec {
        include: vec!["^/docs/".to_owned()],
        exclude: vec![r"\.pdf$".to_owned()],
        ..crawl_of(10, 2, SitemapUse::Skip)
    });
    let request = request(&spec);
    let patterns = Patterns::compile(&request.include, &request.exclude).unwrap();
    let rules = rules(&spec, &patterns);
    let mut crawl = started(
        &rules,
        request,
        &[
            "https://example.com/blog",
            "https://example.com/docs/a",
            "https://example.com/docs/a.pdf",
        ],
    );
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), ["https://example.com/docs/a"]);
}

#[test]
fn at_its_deadline_it_delivers_what_it_got() {
    let spec = spec(crawl_of(3, 2, SitemapUse::Skip));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = started(&rules, request, &["https://example.com/a"]);
    let _ = crawl.next(&rules, request, 0);
    let cut = Cut {
        why: "its task's time ran out (600000 ms)".to_owned(),
        reason: FailureReason::Timeout,
    };
    let Over::Delivered {
        delivered: Walked::Pages(pages),
        words,
    } = crawl.close(request, Some(&cut), 1)
    else {
        panic!("not delivered");
    };
    assert_eq!(pages.len(), 1);
    assert_eq!(
        words,
        "1 pages collected, 0 failed; stopped: its task's time ran out (600000 ms), 1 pages still out or not begun"
    );
}

#[test]
fn at_its_deadline_with_no_start_page_it_fails() {
    let spec = spec(crawl_of(3, 2, SitemapUse::Skip));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let (crawl, _) = Crawl::begin(&rules, request(&spec), rules.start().unwrap()).unwrap();
    let cut = Cut {
        why: "its task's time ran out (600000 ms)".to_owned(),
        reason: FailureReason::Timeout,
    };
    let Over::Failed(failure) = crawl.close(request(&spec), Some(&cut), 1) else {
        panic!("delivered");
    };
    assert_eq!(
        failure.message,
        "the start page was not collected: its task's time ran out (600000 ms)"
    );
    assert_eq!(failure.reason, FailureReason::Timeout);
}

#[test]
fn what_it_asks_its_children_for_is_read_from_its_request() {
    let start = Url::parse("https://example.com/docs/intro").unwrap();
    let only = crawl_of(10, 2, SitemapUse::Only);
    assert_eq!(
        reads(&only, &start, None),
        Reads {
            links: false,
            files: true
        }
    );
    // Under the start itself, the start page may widen its scope.
    assert_eq!(
        reads(&only, &start, Some(&start)),
        Reads {
            links: true,
            files: true
        }
    );
    let alone = crawl_of(10, 0, SitemapUse::Include);
    assert_eq!(
        reads(&alone, &start, None),
        Reads {
            links: false,
            files: false
        }
    );
    let skip = crawl_of(10, 1, SitemapUse::Skip);
    assert_eq!(
        reads(&skip, &start, None),
        Reads {
            links: true,
            files: false
        }
    );
}

// ---- robots.txt ---------------------------------------------------------

const ROBOTS: &str = "https://example.com/robots.txt";

/// A robots.txt of `text` that names `sitemaps`, read.
fn robots_read(text: &str, sitemaps: &[&str]) -> FileEnd {
    FileEnd::Read(FileRead {
        sitemaps: sitemaps.iter().map(|&one| one.to_owned()).collect(),
        urls: Vec::new(),
        robots: Some(text.to_owned()),
    })
}

/// A crawl that keeps to its robots.txt, begun: its first asks are its robots.txt alone.
fn begun_keeping(rules: &Rules<'_>, request: &CrawlSpec) -> Crawl {
    let (crawl, asks) = Crawl::begin(rules, request, rules.start().unwrap()).unwrap();
    assert_eq!(urls(&asks), [ROBOTS]);
    crawl
}

/// The crawl `crawl` once its robots.txt ended as `end` and its start page was asked.
fn robots_ended(rules: &Rules<'_>, request: &CrawlSpec, crawl: &mut Crawl, end: FileEnd) {
    let failure = crawl.take_file(
        rules,
        request,
        &asked(ROBOTS, Purpose::File),
        end,
        &mut Vec::new(),
    );
    assert_eq!(failure, None);
    let (asks, over) = crawl.next(rules, request, 0);
    assert!(!over);
    assert_eq!(urls(&asks), [START]);
    assert_eq!(asks[0].purpose, Purpose::Start);
}

/// The start page of `crawl` collected, linking `to`.
fn start_collected(rules: &Rules<'_>, request: &CrawlSpec, crawl: &mut Crawl, to: &[&str]) {
    let end = collected(Uuid::from_u128(10), START, None, &[TEXT, LINKS]);
    let failure = crawl
        .take_page(
            rules,
            request,
            &asked(START, Purpose::Start),
            &end,
            &links(to),
        )
        .unwrap();
    assert_eq!(failure, None);
}

#[test]
fn keeping_to_robots_txt_it_asks_that_first_even_reading_no_sitemap() {
    let spec = spec(keeping_robots(crawl_of(10, 2, SitemapUse::Skip)));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut crawl, asks) = Crawl::begin(&rules, request, rules.start().unwrap()).unwrap();
    assert_eq!(urls(&asks), [ROBOTS]);
    assert_eq!(
        (asks[0].purpose, asks[0].formats.as_slice()),
        (Purpose::File, [SITEMAP].as_slice())
    );
    // Nothing more while it is out.
    let (asks, over) = crawl.next(&rules, request, 1);
    assert!(asks.is_empty() && !over);
    robots_ended(
        &rules,
        request,
        &mut crawl,
        robots_read("User-agent: *\nDisallow: /private\n", &[]),
    );
}

#[test]
fn with_sitemaps_only_it_asks_its_robots_txt_once_beside_the_root_sitemap() {
    let spec = spec(keeping_robots(crawl_of(10, 2, SitemapUse::Only)));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut crawl, asks) = Crawl::begin(&rules, request, rules.start().unwrap()).unwrap();
    assert_eq!(urls(&asks), [ROBOTS, "https://example.com/sitemap.xml"]);
    // The walk takes the robots.txt as it ends: the file it names is asked, then the start page.
    let failure = crawl.take_file(
        &rules,
        request,
        &asked(ROBOTS, Purpose::File),
        robots_read(
            "User-agent: *\nDisallow: /private\n",
            &["https://example.com/pages.xml"],
        ),
        &mut Vec::new(),
    );
    assert_eq!(failure, None);
    let (asks, _) = crawl.next(&rules, request, 1);
    assert_eq!(urls(&asks), [START]);
}

#[test]
fn a_start_its_robots_txt_disallows_fails_the_crawl_with_nothing_collected() {
    let spec = spec(keeping_robots(crawl_of(10, 2, SitemapUse::Include)));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = begun_keeping(&rules, request);
    let failure = crawl
        .take_file(
            &rules,
            request,
            &asked(ROBOTS, Purpose::File),
            robots_read("User-agent: *\nDisallow: /\n", &[]),
            &mut Vec::new(),
        )
        .unwrap();
    assert_eq!(
        failure.message,
        "the start page was not collected: robots.txt disallows it"
    );
    assert_eq!(failure.reason, FailureReason::Disallowed);
}

#[test]
fn a_start_page_that_replied_at_an_address_the_planner_does_not_write_fails_the_crawl() {
    let spec = spec(crawl_of(10, 2, SitemapUse::Skip));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut crawl, _) = Crawl::begin(&rules, request, rules.start().unwrap()).unwrap();
    let end = collected(
        Uuid::from_u128(10),
        START,
        Some("http://127.0.0.1/home"),
        &[TEXT, LINKS],
    );
    let failure = crawl
        .take_page(
            &rules,
            request,
            &asked(START, Purpose::Start),
            &end,
            &links(&[]),
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        failure.message,
        "the start page was not collected: it replied at http://127.0.0.1/home, no address the \
         planner writes"
    );
    assert_eq!(failure.reason, FailureReason::BadAddress);
}

#[test]
fn a_page_that_replied_at_an_address_the_planner_does_not_write_is_counted_failed() {
    let spec = spec(crawl_of(3, 2, SitemapUse::Skip));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = started(&rules, request, &["https://example.com/a"]);
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), ["https://example.com/a"]);
    let end = collected(
        Uuid::from_u128(11),
        "https://example.com/a",
        Some("http://10.0.0.1/a"),
        &[TEXT, LINKS],
    );
    let failure = crawl
        .take_page(
            &rules,
            request,
            &asked("https://example.com/a", Purpose::Page(1)),
            &end,
            &links(&["https://example.com/b"]),
        )
        .unwrap();
    assert!(failure.is_none());
    let (asks, over) = crawl.next(&rules, request, 0);
    assert!(asks.is_empty(), "its links are not read");
    assert!(over);
    let Over::Delivered {
        delivered: Walked::Pages(pages),
        words,
    } = crawl.close(request, None, 0)
    else {
        panic!("not delivered");
    };
    assert_eq!(pages.len(), 1);
    assert!(words.starts_with("1 pages collected, 1 failed"), "{words}");
}

#[test]
fn a_start_page_that_replied_where_robots_txt_disallows_fails_the_crawl() {
    let spec = spec(keeping_robots(crawl_of(10, 2, SitemapUse::Skip)));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = begun_keeping(&rules, request);
    robots_ended(
        &rules,
        request,
        &mut crawl,
        robots_read("User-agent: *\nDisallow: /old\n", &[]),
    );
    let end = collected(
        Uuid::from_u128(10),
        START,
        Some("https://example.com/old/home"),
        &[TEXT, LINKS],
    );
    let failure = crawl
        .take_page(
            &rules,
            request,
            &asked(START, Purpose::Start),
            &end,
            &links(&[]),
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        failure.message,
        "the start page was not collected: robots.txt disallows it"
    );
    assert_eq!(failure.reason, FailureReason::Disallowed);
    assert_eq!(failure.blame(), Blame::Request);
}

#[test]
fn an_address_robots_txt_disallows_is_not_followed_and_is_counted() {
    let spec = spec(keeping_robots(crawl_of(10, 2, SitemapUse::Skip)));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = begun_keeping(&rules, request);
    // Another crawler's group is none of its rules.
    let text = "User-agent: Googlebot\nDisallow: /\n\nUser-agent: *\nDisallow: /private\nAllow: /private/open\n";
    robots_ended(&rules, request, &mut crawl, robots_read(text, &[]));
    start_collected(
        &rules,
        request,
        &mut crawl,
        &[
            "https://example.com/a",
            "https://example.com/private/x",
            "https://example.com/private/open",
        ],
    );
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(
        urls(&asks),
        ["https://example.com/a", "https://example.com/private/open"]
    );
    let Over::Delivered { words, .. } = crawl.close(request, None, 0) else {
        panic!("not delivered");
    };
    assert_eq!(
        words,
        "1 pages collected, 0 failed; stopped: no address is left to follow within 2 links of the start; \
         1 addresses were disallowed by robots.txt"
    );
}

#[test]
fn a_page_that_redirected_into_a_disallowed_path_is_not_collected_and_counted_failed() {
    let spec = spec(keeping_robots(crawl_of(10, 2, SitemapUse::Skip)));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = begun_keeping(&rules, request);
    robots_ended(
        &rules,
        request,
        &mut crawl,
        robots_read("User-agent: *\nDisallow: /private\n", &[]),
    );
    start_collected(&rules, request, &mut crawl, &["https://example.com/a"]);
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), ["https://example.com/a"]);
    let end = collected(
        Uuid::from_u128(11),
        "https://example.com/a",
        Some("https://example.com/private/a"),
        &[TEXT, LINKS],
    );
    let failure = crawl
        .take_page(
            &rules,
            request,
            &asked("https://example.com/a", Purpose::Page(1)),
            &end,
            &links(&["https://example.com/b"]),
        )
        .unwrap();
    assert_eq!(failure, None);
    // Its links are not read: nothing is left to ask.
    let (asks, over) = crawl.next(&rules, request, 0);
    assert!(asks.is_empty() && over);
    let Over::Delivered {
        delivered: Walked::Pages(pages),
        words,
    } = crawl.close(request, None, 0)
    else {
        panic!("not delivered");
    };
    assert_eq!(pages.len(), 1);
    assert_eq!(
        words,
        "1 pages collected, 1 failed; stopped: no address is left to follow within 2 links of the start; \
         1 addresses were disallowed by robots.txt"
    );
}

#[test]
fn ignoring_robots_txt_it_reads_no_rule_of_it() {
    // Its first turn as before: with `sitemap: only`, its robots.txt and `/sitemap.xml` beside its
    // start page.
    let spec = spec(crawl_of(10, 2, SitemapUse::Only));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let (mut crawl, asks) = Crawl::begin(&rules, request, rules.start().unwrap()).unwrap();
    assert_eq!(
        urls(&asks),
        [ROBOTS, "https://example.com/sitemap.xml", START]
    );
    // Its robots.txt disallowing everything fails nothing and holds back no address.
    let failure = crawl.take_file(
        &rules,
        request,
        &asked(ROBOTS, Purpose::File),
        robots_read("User-agent: *\nDisallow: /\n", &[]),
        &mut Vec::new(),
    );
    assert_eq!(failure, None);
    crawl.take_file(
        &rules,
        request,
        &asked("https://example.com/sitemap.xml", Purpose::File),
        FileEnd::Read(FileRead {
            sitemaps: Vec::new(),
            urls: vec!["https://example.com/private".to_owned()],
            robots: None,
        }),
        &mut Vec::new(),
    );
    start_collected(&rules, request, &mut crawl, &[]);
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), ["https://example.com/private"]);
}

#[test]
fn a_robots_txt_that_failed_allows_everything() {
    let spec = spec(keeping_robots(crawl_of(10, 2, SitemapUse::Skip)));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = begun_keeping(&rules, request);
    robots_ended(
        &rules,
        request,
        &mut crawl,
        FileEnd::Failed(Failure::new(
            FailureReason::HttpStatus,
            "the site answered 404",
        )),
    );
    start_collected(
        &rules,
        request,
        &mut crawl,
        &["https://example.com/private"],
    );
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), ["https://example.com/private"]);
}

#[test]
fn the_sitemaps_walk_takes_the_robots_txt_read_first_and_asks_it_no_more() {
    let spec = spec(keeping_robots(crawl_of(3, 2, SitemapUse::Include)));
    let patterns = Patterns::default();
    let rules = rules(&spec, &patterns);
    let request = request(&spec);
    let mut crawl = begun_keeping(&rules, request);
    robots_ended(
        &rules,
        request,
        &mut crawl,
        robots_read(
            "User-agent: *\nDisallow: /private\n",
            &["https://example.com/pages.xml"],
        ),
    );
    start_collected(&rules, request, &mut crawl, &["https://example.com/a"]);
    // Few addresses: it reads the sitemaps, its robots.txt among them already read.
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(
        urls(&asks),
        ["https://example.com/sitemap.xml", "https://example.com/a"]
    );
    crawl.take_file(
        &rules,
        request,
        &asked("https://example.com/sitemap.xml", Purpose::File),
        FileEnd::Read(FileRead {
            sitemaps: Vec::new(),
            urls: vec![
                "https://example.com/private/p".to_owned(),
                "https://example.com/s1".to_owned(),
            ],
            robots: None,
        }),
        &mut Vec::new(),
    );
    // The file robots.txt names comes next; the address it disallows does not.
    let (asks, _) = crawl.next(&rules, request, 1);
    assert_eq!(
        urls(&asks),
        ["https://example.com/pages.xml", "https://example.com/s1"]
    );
    assert!(!urls(&asks).contains(&ROBOTS));
}

// ---- robots.txt's Crawl-delay -----------------------------------------

/// What a turn of `spec`'s made at `now_ms` decides by.
fn at<'a>(spec: &'a TaskSpec, patterns: &'a Patterns, now_ms: u64) -> Rules<'a> {
    Rules {
        now_ms,
        ..rules(spec, patterns)
    }
}

#[test]
fn its_robots_txts_crawl_delay_paces_it_one_child_at_a_time() {
    let spec = spec(keeping_robots(crawl_of(10, 2, SitemapUse::Skip)));
    let patterns = Patterns::default();
    let request = request(&spec);
    // Its robots.txt is made at T0 and read 10 ms on.
    let mut crawl = begun_keeping(&at(&spec, &patterns, T0), request);
    let read = robots_read("User-agent: *\nCrawl-delay: 1.5\n", &[]);
    let rules = at(&spec, &patterns, T0 + 10);
    assert_eq!(
        crawl.take_file(
            &rules,
            request,
            &asked(ROBOTS, Purpose::File),
            read,
            &mut Vec::new()
        ),
        None
    );
    // The start page waits the delay from the robots.txt's making, and what it holds back keeps the
    // crawl from being over.
    let (asks, over) = crawl.next(&rules, request, 0);
    assert!(asks.is_empty() && !over);
    assert_eq!(crawl.pace_due(&rules, request, 0), Some(T0 + 1_500));
    let rules = at(&spec, &patterns, T0 + 1_500);
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), [START]);
    assert_eq!(
        crawl.pace_due(&rules, request, 1),
        None,
        "nothing more to ask"
    );

    // Its links are held back the same way, one a turn, in the frontier's order.
    let a = "https://example.com/a";
    let b = "https://example.com/b";
    let c = "https://example.com/c";
    let rules = at(&spec, &patterns, T0 + 2_000);
    start_collected(&rules, request, &mut crawl, &[a, b, c]);
    let (asks, over) = crawl.next(&rules, request, 0);
    assert!(asks.is_empty() && !over);
    assert_eq!(crawl.pace_due(&rules, request, 0), Some(T0 + 3_000));
    let rules = at(&spec, &patterns, T0 + 3_000);
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), [a]);
    // Asked again in the same turn (another end heard): nothing.
    let (asks, over) = crawl.next(&rules, request, 1);
    assert!(asks.is_empty() && !over);
    assert_eq!(crawl.pace_due(&rules, request, 1), Some(T0 + 4_500));
    // Woken before it is due: nothing, and the same due.
    let rules = at(&spec, &patterns, T0 + 4_000);
    let (asks, _) = crawl.next(&rules, request, 1);
    assert!(asks.is_empty());
    assert_eq!(crawl.pace_due(&rules, request, 1), Some(T0 + 4_500));
    let rules = at(&spec, &patterns, T0 + 4_500);
    let (asks, _) = crawl.next(&rules, request, 1);
    assert_eq!(urls(&asks), [b]);

    let Over::Delivered { words, .. } = crawl.close(request, None, 2) else {
        panic!("not delivered");
    };
    assert_eq!(
        words,
        "1 pages collected, 0 failed; stopped: no address is left to follow within 2 links of the start; \
         1 addresses found were not followed"
    );
}

#[test]
fn a_sitemap_file_is_paced_as_a_page_is_and_goes_first() {
    let spec = spec(keeping_robots(crawl_of(10, 2, SitemapUse::Include)));
    let patterns = Patterns::default();
    let request = request(&spec);
    let mut crawl = begun_keeping(&at(&spec, &patterns, T0), request);
    let read = robots_read("User-agent: *\nCrawl-delay: 2\n", &[]);
    let rules = at(&spec, &patterns, T0 + 2_000);
    crawl.take_file(
        &rules,
        request,
        &asked(ROBOTS, Purpose::File),
        read,
        &mut Vec::new(),
    );
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), [START]);
    // Few addresses: its sitemaps are read, `/sitemap.xml` first.
    let rules = at(&spec, &patterns, T0 + 4_000);
    start_collected(&rules, request, &mut crawl, &["https://example.com/a"]);
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(urls(&asks), ["https://example.com/sitemap.xml"]);
    assert_eq!(crawl.pace_due(&rules, request, 1), Some(T0 + 6_000));
    let rules = at(&spec, &patterns, T0 + 6_000);
    let (asks, _) = crawl.next(&rules, request, 1);
    assert_eq!(urls(&asks), ["https://example.com/a"]);
}

#[test]
fn a_robots_txt_naming_no_delay_paces_nothing() {
    let spec = spec(keeping_robots(crawl_of(10, 2, SitemapUse::Skip)));
    let patterns = Patterns::default();
    let request = request(&spec);
    let rules = at(&spec, &patterns, T0);
    let mut crawl = begun_keeping(&rules, request);
    robots_ended(
        &rules,
        request,
        &mut crawl,
        robots_read("User-agent: *\nDisallow: /private\n", &[]),
    );
    start_collected(
        &rules,
        request,
        &mut crawl,
        &["https://example.com/a", "https://example.com/b"],
    );
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(
        urls(&asks),
        ["https://example.com/a", "https://example.com/b"]
    );
    assert_eq!(crawl.pace_due(&rules, request, 2), None);
    assert!(!crawl.is_paced());
}

#[test]
fn ignoring_robots_txt_its_crawl_delay_paces_nothing() {
    let spec = spec(crawl_of(10, 2, SitemapUse::Only));
    let patterns = Patterns::default();
    let request = request(&spec);
    let rules = at(&spec, &patterns, T0);
    let (mut crawl, asks) = Crawl::begin(&rules, request, rules.start().unwrap()).unwrap();
    assert_eq!(
        urls(&asks),
        [ROBOTS, "https://example.com/sitemap.xml", START]
    );
    let rules = at(&spec, &patterns, T0 + 10);
    let read = robots_read("User-agent: *\nCrawl-delay: 30\n", &[]);
    crawl.take_file(
        &rules,
        request,
        &asked(ROBOTS, Purpose::File),
        read,
        &mut Vec::new(),
    );
    crawl.take_file(
        &rules,
        request,
        &asked("https://example.com/sitemap.xml", Purpose::File),
        FileEnd::Read(FileRead {
            sitemaps: Vec::new(),
            urls: vec![
                "https://example.com/a".to_owned(),
                "https://example.com/b".to_owned(),
            ],
            robots: None,
        }),
        &mut Vec::new(),
    );
    start_collected(&rules, request, &mut crawl, &[]);
    let (asks, _) = crawl.next(&rules, request, 0);
    assert_eq!(
        urls(&asks),
        ["https://example.com/a", "https://example.com/b"]
    );
    assert_eq!(crawl.pace_due(&rules, request, 2), None);
    assert!(!crawl.is_paced());
}
