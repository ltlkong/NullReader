//! The sitemap walk.

use nr_shared::model::FailureReason;
use nr_testing::site::PassThrough;

use super::*;

const WRITING: Writing<'static> = Writing {
    cleaner: &PassThrough,
    allow_private: false,
};

fn begin() -> (Walk, Vec<Addr>) {
    Walk::begin(
        &Url::parse("https://example.com/docs/intro").unwrap(),
        &WRITING,
    )
}

fn file(url: &str) -> Addr {
    WRITING.of(url).unwrap().addr
}

fn read(sitemaps: &[&str], urls: &[&str]) -> FileEnd {
    let owned = |given: &[&str]| given.iter().map(|&one| one.to_owned()).collect();
    FileEnd::Read(FileRead {
        sitemaps: owned(sitemaps),
        urls: owned(urls),
        robots: None,
    })
}

fn failed(why: &str) -> FileEnd {
    FileEnd::Failed(Failure::new(FailureReason::HttpStatus, why))
}

fn urls(files: &[Addr]) -> Vec<&str> {
    files.iter().map(|file| file.url.as_str()).collect()
}

#[test]
fn it_begins_at_the_sites_robots_and_its_root_sitemap_together() {
    let (_, files) = begin();
    assert_eq!(
        urls(&files),
        [
            "https://example.com/robots.txt",
            "https://example.com/sitemap.xml"
        ]
    );
}

#[test]
fn the_files_named_go_one_at_a_time_until_one_lists_then_by_the_average() {
    let (mut walk, _) = begin();
    let listed = walk.take(
        &file("https://example.com/robots.txt"),
        read(
            &[
                "https://example.com/a.xml",
                "https://example.com/b.xml",
                "https://example.com/c.xml",
            ],
            &[],
        ),
        &WRITING,
    );
    assert!(listed.is_empty());
    // /sitemap.xml is still out: none other goes while no file listed.
    assert!(walk.next(100, usize::MAX).is_empty());
    let listed = walk.take(
        &file("https://example.com/sitemap.xml"),
        failed("404 not found"),
        &WRITING,
    );
    assert!(listed.is_empty());
    assert_eq!(
        urls(&walk.next(100, usize::MAX)),
        ["https://example.com/a.xml"]
    );
    let listed = walk.take(
        &file("https://example.com/a.xml"),
        read(&[], &["https://example.com/1", "https://example.com/2"]),
        &WRITING,
    );
    assert_eq!(listed, ["https://example.com/1", "https://example.com/2"]);
    // Two a file: 3 wanted take two files, both left.
    assert_eq!(
        urls(&walk.next(3, usize::MAX)),
        ["https://example.com/b.xml", "https://example.com/c.xml"]
    );
    assert!(walk.next(0, usize::MAX).is_empty());
}

#[test]
fn none_is_asked_while_nothing_is_wanted() {
    let (mut walk, _) = begin();
    walk.take(
        &file("https://example.com/robots.txt"),
        read(&["https://example.com/a.xml"], &[]),
        &WRITING,
    );
    walk.take(
        &file("https://example.com/sitemap.xml"),
        failed("404"),
        &WRITING,
    );
    assert!(walk.next(0, usize::MAX).is_empty());
    assert!(walk.next(-5, usize::MAX).is_empty());
    assert!(walk.left_unread());
}

#[test]
fn a_file_is_asked_once_however_often_it_is_named() {
    let (mut walk, _) = begin();
    walk.take(
        &file("https://example.com/robots.txt"),
        read(
            &[
                "https://example.com/sitemap.xml",
                "https://example.com/a.xml",
            ],
            &[],
        ),
        &WRITING,
    );
    walk.take(
        &file("https://example.com/sitemap.xml"),
        read(
            &["https://example.com/a.xml", "https://example.com/a.xml#x"],
            &[],
        ),
        &WRITING,
    );
    assert_eq!(
        urls(&walk.next(10, usize::MAX)),
        ["https://example.com/a.xml"]
    );
    assert!(walk.next(10, usize::MAX).is_empty());
}

#[test]
fn no_more_files_than_the_most_are_read_and_the_rest_are_left_unread() {
    let (mut walk, _) = begin();
    let named: Vec<String> = (0..MOST_FILES + 5)
        .map(|n| format!("https://example.com/part-{n}.xml"))
        .collect();
    let named: Vec<&str> = named.iter().map(String::as_str).collect();
    walk.take(
        &file("https://example.com/sitemap.xml"),
        read(&named, &[]),
        &WRITING,
    );
    walk.take(
        &file("https://example.com/robots.txt"),
        read(&[], &[]),
        &WRITING,
    );
    // robots.txt and /sitemap.xml are two of the most.
    let mut asked = 0;
    loop {
        let next = walk.next(1, usize::MAX);
        if next.is_empty() {
            break;
        }
        asked += next.len();
        for one in next {
            walk.take(&one, read(&[], &["https://example.com/p"]), &WRITING);
        }
    }
    assert_eq!(asked, MOST_FILES - 2);
    assert!(walk.left_unread());
}

#[test]
fn a_site_with_no_sitemap_says_each_place_looked_at_and_why() {
    let (mut walk, _) = begin();
    walk.take(
        &file("https://example.com/robots.txt"),
        read(&[], &[]),
        &WRITING,
    );
    assert_eq!(walk.no_sitemap(), None, "/sitemap.xml is still out");
    walk.take(
        &file("https://example.com/sitemap.xml"),
        failed("the site answered 404"),
        &WRITING,
    );
    assert_eq!(
        walk.no_sitemap().as_deref(),
        Some(
            "no sitemap was found (https://example.com/robots.txt: names no sitemap; \
             https://example.com/sitemap.xml: the site answered 404)"
        )
    );
    // The places looked at are no files the site names.
    assert!(!walk.left_unread());
    assert_eq!(
        walk.first_failure().map(|f| f.message.as_str()),
        Some("the site answered 404")
    );
}

#[test]
fn a_file_named_that_is_no_address_to_ask_is_said_not_asked() {
    let (mut walk, _) = begin();
    walk.take(
        &file("https://example.com/robots.txt"),
        read(&["ftp://example.com/a.xml"], &[]),
        &WRITING,
    );
    walk.take(
        &file("https://example.com/sitemap.xml"),
        failed("the site answered 404"),
        &WRITING,
    );
    assert_eq!(
        walk.no_sitemap().as_deref(),
        Some(
            "no sitemap was found (ftp://example.com/a.xml: not asked: no address to ask \
             (no web address, longer than the planner writes, refused by the cleaning rules, or a private host); \
             https://example.com/sitemap.xml: the site answered 404)"
        )
    );
}

#[test]
fn a_sitemap_read_is_one_found_even_when_it_lists_nothing() {
    let (mut walk, _) = begin();
    walk.take(
        &file("https://example.com/robots.txt"),
        failed("refused"),
        &WRITING,
    );
    walk.take(
        &file("https://example.com/sitemap.xml"),
        read(&[], &[]),
        &WRITING,
    );
    assert_eq!(walk.no_sitemap(), None);
}

#[test]
fn a_file_the_site_names_that_fails_leaves_files_unread() {
    let (mut walk, _) = begin();
    walk.take(
        &file("https://example.com/robots.txt"),
        read(&["https://example.com/a.xml"], &[]),
        &WRITING,
    );
    walk.take(
        &file("https://example.com/sitemap.xml"),
        failed("404"),
        &WRITING,
    );
    let next = walk.next(10, usize::MAX);
    assert!(!walk.left_unread());
    walk.take(&next[0], failed("timed out"), &WRITING);
    assert!(walk.left_unread());
}
