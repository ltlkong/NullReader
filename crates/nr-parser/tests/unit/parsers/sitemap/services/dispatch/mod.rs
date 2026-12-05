//! The sitemap parser as the family runs it.

use bytes::Bytes;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;

fn document(url: &str, body: &'static [u8], stop: CancellationToken) -> Document {
    Document {
        url: Url::parse(url).unwrap(),
        charset: None,
        formats: vec![SITEMAP.format],
        body: Bytes::from_static(body),
        snapshots: Vec::new(),
        pages: crate::page::pages::pages(),
        asked: crate::interfaces::asks::asked(),
        element_traces: crate::interfaces::asks::element_traces(),
        stop: crate::Stop::new(stop),
    }
}

#[test]
fn it_reads_xml_text_other_and_html_and_makes_sitemap_as_json() {
    let parser = SitemapParser;
    let kinds: Vec<&str> = parser.accepts().iter().map(ContentKind::as_str).collect();
    assert_eq!(kinds, ["xml", "text", "other", "html"]);
    assert_eq!(parser.outputs(), [SITEMAP]);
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
    let page = DocumentPage::new(&doc, false);
    let mut out = Outputs::default();
    out.insert(SITEMAP.format, sink);
    // Sinks are bounded: drain while the conversion runs.
    let (done, bytes) = tokio::join!(SitemapParser.convert(doc, page, out), collected.collect());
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
