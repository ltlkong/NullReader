//! A crawl's robots.txt: asked at its start's origin, its rules for every crawler asked of an
//! address's path and query, and everything allowed by a file not read.

use nr_shared::model::FailureReason;
use nr_testing::site::PassThrough;

use super::*;

const WRITING: Writing<'static> = Writing {
    cleaner: &PassThrough,
    allow_private: false,
};

fn begun() -> Robots {
    Robots::begin(
        &Url::parse("https://example.com/docs/intro?x=1").unwrap(),
        &WRITING,
    )
    .unwrap()
}

fn read(text: Option<&str>, sitemaps: &[&str]) -> FileEnd {
    FileEnd::Read(FileRead {
        sitemaps: sitemaps.iter().map(|&one| one.to_owned()).collect(),
        urls: Vec::new(),
        robots: text.map(str::to_owned),
    })
}

/// The robots.txt of `text`, read.
fn of(text: &str) -> Robots {
    let mut robots = begun();
    robots.take(&read(Some(text), &[]));
    robots
}

fn allows(robots: &Robots, url: &str) -> bool {
    robots.allows(&Url::parse(url).unwrap())
}

#[test]
fn it_is_asked_at_the_start_addresss_origin() {
    assert_eq!(begun().file.url, "https://example.com/robots.txt");
    assert!(begun().is_out());
}

#[test]
fn the_group_kept_to_is_every_crawlers() {
    let robots = of("User-agent: Googlebot\n\
                     Disallow: /\n\
                     \n\
                     User-agent: *\n\
                     Disallow: /private\n");
    assert!(allows(&robots, "https://example.com/docs"));
    assert!(!allows(&robots, "https://example.com/private/a"));
}

#[test]
fn the_longest_rule_that_matches_decides_allow_first_at_one_length() {
    let robots = of("User-agent: *\n\
                     Disallow: /shop\n\
                     Allow: /shop/open\n\
                     Disallow: /*.pdf$\n\
                     Allow: /same\n\
                     Disallow: /same\n\
                     Disallow: /search?q=\n");
    assert!(!allows(&robots, "https://example.com/shop/cart"));
    assert!(allows(&robots, "https://example.com/shop/open/a"));
    assert!(!allows(&robots, "https://example.com/docs/a.pdf"));
    assert!(allows(&robots, "https://example.com/docs/a.pdf?page=2"));
    assert!(allows(&robots, "https://example.com/same"));
    // The query is matched; the fragment is not.
    assert!(!allows(&robots, "https://example.com/search?q=rust"));
    assert!(allows(&robots, "https://example.com/search"));
    assert!(allows(&robots, "https://example.com/#/shop"));
}

#[test]
fn a_file_with_no_rules_for_every_crawler_allows_everything() {
    let robots = of("User-agent: Googlebot\nDisallow: /\n");
    assert!(allows(&robots, "https://example.com/anything"));
}

#[test]
fn a_file_not_read_allows_everything() {
    let mut robots = begun();
    // While it is out.
    assert!(allows(&robots, "https://example.com/private"));
    // Its text not given.
    robots.take(&read(None, &[]));
    assert!(allows(&robots, "https://example.com/private"));
    // Its child failed: not there, refused.
    let mut robots = begun();
    robots.take(&FileEnd::Failed(Failure::new(
        FailureReason::HttpStatus,
        "the site answered 404",
    )));
    assert!(allows(&robots, "https://example.com/private"));
}

#[test]
fn its_sitemaps_are_kept_for_the_walk_without_its_text() {
    let mut robots = begun();
    assert!(robots.end().is_none());
    robots.take(&read(
        Some("Disallow: /\n"),
        &["https://example.com/pages.xml"],
    ));
    assert!(!robots.is_out());
    let Some(FileEnd::Read(kept)) = robots.end() else {
        panic!("not read");
    };
    assert_eq!(kept.sitemaps, ["https://example.com/pages.xml"]);
    assert!(kept.urls.is_empty() && kept.robots.is_none());
}

#[test]
fn its_state_keeps_its_text_and_compiles_it_again() {
    let robots = of("User-agent: *\nDisallow: /private\n");
    let kept = serde_json::to_string(&robots).unwrap();
    let again: Robots = serde_json::from_str(&kept).unwrap();
    assert_eq!(again, robots);
    assert!(!allows(&again, "https://example.com/private"));
}

#[test]
fn a_start_it_disallows_fails_the_crawl_by_the_request() {
    let failure = start_disallowed();
    assert_eq!(
        failure.message,
        "the start page was not collected: robots.txt disallows it"
    );
    assert_eq!(failure.reason, FailureReason::Disallowed);
}

#[test]
fn its_crawl_delay_is_every_crawlers_groups_in_ms() {
    assert_eq!(
        of("User-agent: *\nCrawl-delay: 2\nDisallow: /x\n").delay_ms(),
        Some(2_000)
    );
    assert_eq!(
        of("User-agent: *\nCrawl-delay: 0.5\n").delay_ms(),
        Some(500)
    );
    // Another crawler's group is none of its delay.
    let others = of("User-agent: Googlebot\n\
                     Crawl-delay: 5\n\
                     \n\
                     User-agent: *\n\
                     Disallow: /private\n");
    assert_eq!(others.delay_ms(), None);
    let ours = of("User-agent: Googlebot\n\
                   Crawl-delay: 5\n\
                   \n\
                   User-agent: *\n\
                   Crawl-delay: 3\n");
    assert_eq!(ours.delay_ms(), Some(3_000));
}

#[test]
fn no_delay_none_above_zero_or_no_file_read_paces_nothing() {
    assert_eq!(of("User-agent: *\nDisallow: /private\n").delay_ms(), None);
    assert_eq!(of("User-agent: *\nCrawl-delay: 0\n").delay_ms(), None);
    assert_eq!(of("User-agent: *\nCrawl-delay: -1\n").delay_ms(), None);
    assert_eq!(begun().delay_ms(), None, "while it is out");
    let mut failed = begun();
    failed.take(&FileEnd::Failed(nr_shared::model::Failure::new(
        FailureReason::HttpStatus,
        "the site answered 404",
    )));
    assert_eq!(failed.delay_ms(), None);
}

/// A text whose rules `texting_robots` cannot compile is noted, with why, and allows everything.
#[test]
fn a_text_that_does_not_parse_is_noted_and_allows_everything() {
    let mut robots = begun();
    let rule = format!("User-agent: *\nDisallow: /private{}$\n", "*a".repeat(5_000));
    let note = robots.take(&read(Some(&rule), &[])).expect("noted");
    assert!(
        note.starts_with("https://example.com/robots.txt: its rules do not parse"),
        "{note}"
    );
    assert!(allows(&robots, "https://example.com/private"));
    assert_eq!(robots.delay_ms(), None);
    let mut parsed = begun();
    assert_eq!(
        parsed.take(&read(Some("User-agent: *\nDisallow: /x\n"), &[])),
        None
    );
}
