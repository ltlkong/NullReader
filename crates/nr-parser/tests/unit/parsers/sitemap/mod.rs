//! Sitemap reading cases: robots.txt `Sitemap:` lines, sitemaps and indexes, text lists, gzip
//! regardless of address, the protocol's size bound, and non-sitemaps.

use std::io::Write;

use bytes::Bytes;
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;

/// A file read as written.
const FILE: &str = "https://shop.test/sitemap.xml";
const NAMESPACE: &str = "http://www.sitemaps.org/schemas/sitemap/0.9";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/parsers/sitemap/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// What the reading makes of `body`, come from `file`.
fn read(body: &[u8], file: &str) -> Result<SitemapPart, ParseError> {
    of_file(
        body,
        Some(&Url::parse(file).unwrap()),
        &Stop::new(CancellationToken::new()),
    )
}

/// The same, as its JSON.
fn named(body: &[u8], file: &str) -> Value {
    serde_json::from_slice(&read(body, file).unwrap().to_json()).unwrap()
}

/// Why the reading of `body`, come from [`FILE`], failed.
fn refused(body: &[u8]) -> ParseError {
    read(body, FILE).unwrap_err()
}

/// What `err` says, with its causes, as a parse's failure shows it.
fn says(err: &ParseError) -> String {
    nr_shared::error::chain(err).to_string()
}

fn gzip(body: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(body).unwrap();
    encoder.finish().unwrap()
}

fn urlset(urls: &[String]) -> String {
    let mut entries = String::new();
    for url in urls {
        entries.push_str("<url><loc>");
        entries.push_str(url);
        entries.push_str("</loc><lastmod>2026-11-01</lastmod></url>");
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="{NAMESPACE}">{entries}</urlset>"#
    )
}

#[test]
fn a_robots_txt_gives_the_sitemaps_its_lines_name_resolved_each_once() {
    assert_eq!(
        named(&fixture("robots.txt"), "https://shop.test/robots.txt"),
        json!({
            "sitemaps": [
                "https://shop.test/sitemap/index.xml",
                "https://shop.test/news-sitemap.xml",
                "https://cdn.shop.test/products.xml.gz",
                "https://shop.test/after-a-group.xml",
            ],
            "urls": [],
            "robots": String::from_utf8(fixture("robots.txt")).unwrap(),
        })
    );
}

#[test]
fn a_robots_txt_that_names_none_is_no_failure() {
    for body in [
        &b"User-agent: *\nDisallow:\n"[..],
        b"",
        b"<html><body>Not here</body></html>",
    ] {
        assert_eq!(
            named(body, "https://shop.test/robots.txt?from=crawl"),
            json!({"sitemaps": [], "urls": [], "robots": String::from_utf8(body.to_vec()).unwrap()})
        );
    }
}

#[test]
fn a_robots_txt_gives_its_text_as_read_and_any_other_file_none() {
    // Decompressed, its byte order mark read off.
    let body = [
        b"\xEF\xBB\xBF".as_slice(),
        b"User-agent: *\nDisallow: /cart\n",
    ]
    .concat();
    assert_eq!(
        named(&gzip(&body), "https://shop.test/robots.txt")["robots"],
        "User-agent: *\nDisallow: /cart\n"
    );
    // Past 500 KiB, cut at a line's end.
    let line = format!("Disallow: /{}\n", "a".repeat(1_000));
    let long = line.repeat(600);
    let given = named(long.as_bytes(), "https://shop.test/robots.txt")["robots"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(given.len(), 512_000 / line.len() * line.len());
    assert!(long.starts_with(&given) && given.ends_with('\n'));
    // A sitemap, an index and a text list give none.
    for (body, file) in [
        (fixture("urlset.xml"), FILE),
        (fixture("sitemapindex.xml"), FILE),
        (
            b"https://shop.test/a\n".to_vec(),
            "https://shop.test/sitemap.txt",
        ),
    ] {
        assert!(named(&body, file).get("robots").is_none(), "{file}");
    }
}

#[test]
fn a_file_elsewhere_is_no_robots_txt() {
    assert!(matches!(
        read(&fixture("robots.txt"), "https://shop.test/robots.txt/sitemap"),
        Err(err @ ParseError::Convert(_)) if says(&err) == "no sitemap: a text that is no list of addresses"
    ));
}

#[test]
fn a_sitemap_gives_the_addresses_its_entries_first_locs_hold() {
    assert_eq!(
        named(&fixture("urlset.xml"), FILE),
        json!({
            "sitemaps": [],
            "urls": [
                "https://shop.test/a",
                "https://shop.test/b?x=1&y=2",
                "https://shop.test/c?q=a&b",
                "https://shop.test/relative/d",
                "https://shop.test/e",
                "https://shop.test/caf%C3%A9",
            ],
        })
    );
}

#[test]
fn a_sitemap_index_gives_the_files_it_names_and_no_address() {
    assert_eq!(
        named(&fixture("sitemapindex.xml"), FILE),
        json!({
            "sitemaps": [
                "https://shop.test/sitemap-1.xml",
                "https://shop.test/sitemap-2.xml.gz",
                "https://shop.test/sitemap-3.xml",
            ],
            "urls": [],
        })
    );
}

#[test]
fn a_namespace_prefix_and_an_image_extension_change_nothing() {
    assert_eq!(
        named(&fixture("prefixed.xml"), FILE),
        json!({"sitemaps": [], "urls": ["https://shop.test/p/1", "https://shop.test/p/2"]})
    );
}

#[test]
fn a_compressed_file_is_read_by_its_bytes_whatever_its_address_says() {
    let compressed = gzip(&fixture("urlset.xml"));
    for file in [
        "https://shop.test/sitemap.xml.gz",
        FILE,
        "https://shop.test/sitemap",
    ] {
        assert_eq!(
            named(&compressed, file),
            named(&fixture("urlset.xml"), FILE),
            "{file}"
        );
    }
    // A compressed robots.txt is read as well.
    assert_eq!(
        named(
            &gzip(&fixture("robots.txt")),
            "https://shop.test/robots.txt"
        ),
        named(&fixture("robots.txt"), "https://shop.test/robots.txt")
    );
    // An uncompressed file at a `.gz` address is read as it came.
    assert_eq!(
        named(
            &fixture("sitemapindex.xml"),
            "https://shop.test/sitemap.xml.gz"
        )["sitemaps"][0],
        "https://shop.test/sitemap-1.xml"
    );
}

#[test]
fn a_compressed_file_cut_short_does_not_decompress() {
    let compressed = gzip(&fixture("urlset.xml"));
    assert!(matches!(
        refused(&compressed[..compressed.len() / 2]),
        err @ ParseError::Convert(_) if says(&err).starts_with("the compressed sitemap does not decompress: ")
    ));
}

#[test]
fn a_byte_order_mark_and_white_space_before_the_document_are_read_off() {
    let body = [
        b"\xEF\xBB\xBF\r\n  \t".as_slice(),
        &fixture("sitemapindex.xml"),
    ]
    .concat();
    assert_eq!(
        named(&body, FILE),
        named(&fixture("sitemapindex.xml"), FILE)
    );
    let body = [b"\xEF\xBB\xBF".as_slice(), b"https://shop.test/a\n"].concat();
    assert_eq!(
        named(&body, FILE),
        json!({"sitemaps": [], "urls": ["https://shop.test/a"]})
    );
    let body = [b"\xEF\xBB\xBF".as_slice(), &fixture("robots.txt")].concat();
    assert_eq!(
        named(&body, "https://shop.test/robots.txt")["sitemaps"][0],
        "https://shop.test/sitemap/index.xml"
    );
}

#[test]
fn a_text_sitemap_gives_its_lines_each_once() {
    assert_eq!(
        named(&fixture("list.txt"), "https://shop.test/sitemap.txt"),
        json!({
            "sitemaps": [],
            "urls": ["https://shop.test/a", "https://shop.test/b", "https://shop.test/c"],
        })
    );
}

#[test]
fn xml_sent_as_a_text_is_read_as_xml() {
    // The reading goes by the file's first character, never its type or its address.
    assert_eq!(
        named(
            &fixture("sitemapindex.xml"),
            "https://shop.test/sitemap.txt"
        ),
        named(&fixture("sitemapindex.xml"), FILE)
    );
}

#[test]
fn a_text_of_lines_that_are_no_whole_web_address_is_no_sitemap() {
    for body in [
        &b"Page not found\n"[..],
        b"https://shop.test/a\n/b\n",
        b"https://shop.test/a\nmailto:shop@shop.test\n",
        b"User-agent: *\nDisallow: /cart\n",
        b"",
        b" \r\n\t\n",
    ] {
        assert!(
            matches!(
                refused(body),
                err @ ParseError::Convert(_) if says(&err) == "no sitemap: a text that is no list of addresses"
            ),
            "{}",
            String::from_utf8_lossy(body)
        );
    }
}

#[test]
fn a_document_of_another_root_is_no_sitemap_saying_which() {
    assert!(matches!(
        refused(&fixture("rss.xml")),
        err @ ParseError::Convert(_) if says(&err) == "no sitemap: an XML document of the root <rss>"
    ));
    assert!(matches!(
        refused(b"<!DOCTYPE html><html><head><title>Shop</title></head><body><p>Hi<br></body></html>"),
        err @ ParseError::Convert(_) if says(&err) == "no sitemap: an XML document of the root <html>"
    ));
}

#[test]
fn xml_not_well_formed_fails() {
    let ill = [
        // Its root never closes.
        format!(r#"<urlset xmlns="{NAMESPACE}"><url><loc>https://shop.test/a</loc>"#),
        // An end tag that is not the open element's.
        format!(r#"<urlset xmlns="{NAMESPACE}"><url><loc>https://shop.test/a</url></urlset>"#),
        // An entity XML does not define.
        format!(
            r#"<urlset xmlns="{NAMESPACE}"><url><loc>https://shop.test/a&nbsp;b</loc></url></urlset>"#
        ),
        // An ampersand alone.
        format!(
            r#"<urlset xmlns="{NAMESPACE}"><url><loc>https://shop.test/a?x=1&y=2</loc></url></urlset>"#
        ),
        // Two roots.
        format!(r#"<urlset xmlns="{NAMESPACE}"></urlset><urlset></urlset>"#),
        // Text past the root.
        format!(r#"<urlset xmlns="{NAMESPACE}"></urlset>and more"#),
        // No element at all.
        "<!-- nothing -->".to_string(),
    ];
    for body in ill {
        assert!(
            matches!(
                refused(body.as_bytes()),
                err @ ParseError::Convert(_) if says(&err).starts_with("not well-formed XML")
            ),
            "{body}"
        );
    }
    // Bytes that are no UTF-8, the protocol's one encoding.
    let body = [
        format!(r#"<urlset xmlns="{NAMESPACE}"><url><loc>https://shop.test/"#).as_bytes(),
        b"\xFF\xFE",
        b"</loc></url></urlset>",
    ]
    .concat();
    assert!(matches!(refused(&body), ParseError::Convert(_)));
}

#[test]
fn a_sitemap_of_more_entries_than_the_protocols_50000_is_read_whole() {
    let urls: Vec<String> = (0..60_000)
        .map(|at| format!("https://shop.test/products/item-{at}"))
        .collect();
    let body = urlset(&urls);
    for body in [body.as_bytes().to_vec(), gzip(body.as_bytes())] {
        let part = read(&body, FILE).unwrap();
        assert_eq!(part.urls.len(), urls.len());
        assert_eq!(
            part.urls.last().map(|url| &**url),
            urls.last().map(String::as_str)
        );
    }
}

#[test]
fn a_file_past_the_protocols_bound_fails_saying_so_as_it_came_and_decompressed() {
    // Zeroed by the allocator as asked for, never read.
    let came = vec![0_u8; 52_428_801];
    assert!(matches!(
        refused(&came),
        err @ ParseError::TooLarge(_)
            if says(&err) == "the sitemap is 52428801 bytes, more than the sitemap protocol's 52428800 bytes"
    ));
    // 52,428,801 spaces, compressed in 51 KB: read as they decompress.
    assert!(matches!(
        refused(&fixture("past-the-bound.gz")),
        err @ ParseError::TooLarge(_)
            if says(&err) == "the compressed sitemap holds, decompressed, more than the sitemap protocol's 52428800 bytes"
    ));
}

#[test]
fn a_told_stop_ends_the_reading_as_canceled() {
    let urls: Vec<String> = (0..1_000)
        .map(|at| format!("https://shop.test/{at}"))
        .collect();
    let stop = CancellationToken::new();
    stop.cancel();
    let file = Url::parse(FILE).unwrap();
    let stop = Stop::new(stop);
    assert!(matches!(
        of_file(urlset(&urls).as_bytes(), Some(&file), &stop),
        Err(ParseError::Canceled)
    ));
    assert!(matches!(
        of_file(urls.join("\n").as_bytes(), Some(&file), &stop),
        Err(ParseError::Canceled)
    ));
}

fn document(url: &str, body: &'static [u8], stop: CancellationToken) -> Document {
    Document {
        url: Some(Url::parse(url).unwrap()),
        kind: ContentKind::from_static("text"),
        charset: None,
        formats: vec![SITEMAP.format],
        body: Bytes::from_static(body),
        snapshots: Vec::new(),
        sheets: Vec::new(),
        pages: crate::page::pages::pages(),
        asked: crate::interfaces::asks::asked(),
        element_traces: crate::interfaces::asks::element_traces(),
        stop: crate::Stop::new(stop),
    }
}

#[test]
fn it_reads_xml_text_other_and_html_and_makes_sitemap_as_json() {
    let parser = SitemapParser;
    let [made] = parser.makes() else {
        panic!("one output, not {:?}", parser.makes());
    };
    assert_eq!(made.format, SITEMAP);
    let kinds: Vec<&str> = made.of.iter().map(ContentKind::as_str).collect();
    assert_eq!(kinds, ["xml", "text", "other", "html"]);
    assert_eq!(
        (&*SITEMAP.extension, &*SITEMAP.content_type, SITEMAP.text),
        ("json", "application/json", true)
    );
}

#[tokio::test]
async fn the_file_is_read_at_the_address_its_reply_came_from() {
    let doc = document(
        "https://www.shop.test/robots.txt",
        b"User-agent: *\nSitemap: /sitemap.xml\n",
        CancellationToken::new(),
    );
    let (sink, mut collected) = crate::interfaces::sink::sink();
    let mut out = Outputs::default();
    out.insert(SITEMAP.format, sink);
    // Sinks are bounded: drain while the conversion runs.
    let (done, bytes) = tokio::join!(SitemapParser.convert(doc, None, out), collected.collect());
    done.unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        serde_json::json!({
            "sitemaps": ["https://www.shop.test/sitemap.xml"],
            "urls": [],
            "robots": "User-agent: *\nSitemap: /sitemap.xml\n",
        })
    );
}

#[tokio::test]
async fn a_told_stop_ends_it_as_canceled_and_writes_nothing() {
    let stop = CancellationToken::new();
    stop.cancel();
    let doc = document(
        "https://shop.test/sitemap.txt",
        b"https://shop.test/a\n",
        stop,
    );
    let (sink, mut collected) = crate::interfaces::sink::sink();
    let (done, bytes) = tokio::join!(run(doc, sink), collected.collect());
    assert!(matches!(done, Err(ParseError::Canceled)), "{done:?}");
    assert!(bytes.is_empty());
}
