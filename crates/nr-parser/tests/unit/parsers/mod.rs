//! The parsers as one: the family registers each kind of file its parsers read with the formats
//! they make of it, and a document whose stop is told is converted by none of them, each ending as
//! told.

use bytes::Bytes;
use tokio_util::sync::CancellationToken;
use url::Url;

use nr_shared::model::ContentKind;

use super::*;
use crate::Stop;

#[test]
fn the_family_accepts_a_page_and_the_kinds_a_sitemap_comes_as() {
    let parsers = Parsers::all();
    let kinds: Vec<(&str, Vec<&str>)> = parsers
        .declaration()
        .accepted()
        .iter()
        .map(|accepted| {
            (
                accepted.content.as_str(),
                accepted.makes.iter().map(Format::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            (
                "html",
                vec![
                    "markdown", "html", "records", "links", "feeds", "media", "tables", "selected",
                    "branding", "sitemap",
                ]
            ),
            ("pdf", vec!["markdown"]),
            ("doc", vec!["markdown"]),
            ("docx", vec!["markdown"]),
            ("odt", vec!["markdown"]),
            ("rtf", vec!["markdown"]),
            ("epub", vec!["markdown"]),
            ("ppt", vec!["markdown"]),
            ("pptx", vec!["markdown"]),
            ("odp", vec!["markdown"]),
            ("xls", vec!["markdown"]),
            ("xlsx", vec!["markdown"]),
            ("xlsb", vec!["markdown"]),
            ("ods", vec!["markdown"]),
            ("csv", vec!["markdown"]),
            ("json", vec!["markdown"]),
            ("text", vec!["markdown", "sitemap"]),
            ("md", vec!["markdown"]),
            ("xml", vec!["sitemap"]),
            ("other", vec!["sitemap"]),
        ]
    );
    assert_eq!(parsers.name(), "html");
}

#[tokio::test]
async fn a_document_told_to_stop_ends_each_conversion_as_canceled() {
    let parsers = Parsers::all();
    let made: Vec<(ContentKind, Format)> = parsers
        .declaration()
        .accepted()
        .iter()
        .flat_map(|accepted| {
            accepted
                .makes
                .iter()
                .map(|format| (accepted.content.clone(), format.clone()))
        })
        .collect();
    for (kind, format) in made {
        let (sink, mut collected) = crate::interfaces::sink::sink();
        let mut out = Outputs::default();
        out.insert(format.clone(), sink);
        let stop = CancellationToken::new();
        stop.cancel();
        let doc = Document {
            url: Some(Url::parse("https://site.example/page").unwrap()),
            kind,
            charset: None,
            formats: vec![format.clone()],
            body: Bytes::from_static(b"<h1>Title</h1><ul><li><a href='/a'>A thing</a></li></ul>"),
            snapshots: Vec::new(),
            sheets: Vec::new(),
            pages: crate::page::pages::pages(),
            asked: crate::interfaces::asks::asked(),
            element_traces: crate::interfaces::asks::element_traces(),
            stop: Stop::new(stop),
        };
        // Sinks are bounded: drain while the conversion runs.
        let (done, written) = tokio::join!(parsers.convert(doc, out), collected.collect());
        assert!(
            matches!(done, Err(ParseError::Canceled)),
            "{format}: {done:?}"
        );
        assert!(written.is_empty(), "{format}");
    }
}

#[tokio::test]
async fn a_kind_no_parser_reads_is_converted_by_none() {
    let format = Format::parse("markdown").unwrap();
    let (sink, mut collected) = crate::interfaces::sink::sink();
    let mut out = Outputs::default();
    out.insert(format.clone(), sink);
    let doc = Document {
        url: Some(Url::parse("https://site.example/page").unwrap()),
        kind: ContentKind::from_static("image"),
        charset: None,
        formats: vec![format],
        body: Bytes::from_static(b"<h1>Title</h1>"),
        snapshots: Vec::new(),
        sheets: Vec::new(),
        pages: crate::page::pages::pages(),
        asked: crate::interfaces::asks::asked(),
        element_traces: crate::interfaces::asks::element_traces(),
        stop: Stop::new(CancellationToken::new()),
    };
    let parsers = Parsers::all();
    let (done, written) = tokio::join!(parsers.convert(doc, out), collected.collect());
    assert!(done.is_ok(), "{done:?}");
    assert!(written.is_empty());
}

/// A sitemap or robots.txt a site serves as a page is read by the sitemap reading all the same, by
/// its bytes.
#[tokio::test]
async fn a_file_served_as_a_page_is_read_as_a_sitemap_by_its_bytes() {
    let format = Format::parse("sitemap").unwrap();
    let read = |body: &'static [u8]| {
        let (sink, collected) = crate::interfaces::sink::sink();
        let mut out = Outputs::default();
        out.insert(format.clone(), sink);
        let doc = Document {
            url: Some(Url::parse("https://site.example/sitemap.xml").unwrap()),
            kind: ContentKind::from_static("html"),
            charset: None,
            formats: vec![format.clone()],
            body: Bytes::from_static(body),
            snapshots: Vec::new(),
            sheets: Vec::new(),
            pages: crate::page::pages::pages(),
            asked: crate::interfaces::asks::asked(),
            element_traces: crate::interfaces::asks::element_traces(),
            stop: Stop::new(CancellationToken::new()),
        };
        (doc, out, collected)
    };
    let parsers = Parsers::all();

    let (doc, out, mut collected) =
        read(b"<html><head><title>Shop</title></head><body><p>Hi</p></body></html>");
    let (done, _) = tokio::join!(parsers.convert(doc, out), collected.collect());
    assert!(
        matches!(&done, Err(err @ ParseError::Convert(_))
            if nr_shared::error::chain(err).to_string() == "no sitemap: an XML document of the root <html>"),
        "{done:?}"
    );

    let (doc, out, mut collected) = read(
        b"<?xml version=\"1.0\"?><urlset><url><loc>https://site.example/a</loc></url></urlset>",
    );
    let (done, bytes) = tokio::join!(parsers.convert(doc, out), collected.collect());
    done.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["urls"], serde_json::json!(["https://site.example/a"]));
}
