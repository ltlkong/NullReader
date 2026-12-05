use bytes::Bytes;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;

fn document(body: Vec<u8>, charset: Option<&str>) -> Document {
    Document {
        url: Url::parse("https://site.example/news").unwrap(),
        charset: charset.map(String::from),
        formats: vec![LINKS.format],
        body: Bytes::from(body),
        snapshots: Vec::new(),
        pages: crate::page::pages::pages(),
        asked: crate::interfaces::asks::asked(),
        element_traces: crate::interfaces::asks::element_traces(),
        stop: crate::Stop::new(CancellationToken::new()),
    }
}

async fn links_of(doc: Document) -> serde_json::Value {
    let (sink, mut collected) = crate::interfaces::sink::sink();
    // Sinks are bounded: drain while the conversion runs.
    let mut out = crate::Outputs::default();
    out.insert(LINKS.format, sink);
    let page = DocumentPage::new(&doc, false);
    let (done, bytes) = tokio::join!(LinksParser.convert(doc, page, out), collected.collect());
    done.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// "Далее" ("further", a pager's next) in windows-1251.
const FURTHER_1251: &[u8] = b"\xC4\xE0\xEB\xE5\xE5";

#[tokio::test]
async fn reads_the_document_by_the_charset_its_reply_named() {
    let html = [
        b"<nav><a href=\"/news?page=2\">".as_slice(),
        FURTHER_1251,
        b"</a></nav>",
    ]
    .concat();
    let out = links_of(document(html.clone(), Some("windows-1251"))).await;
    assert_eq!(out["links"][0]["text"], "Далее");
    assert_eq!(out["next"], "https://site.example/news?page=2");
    // Read as UTF-8, its label is no word.
    let out = links_of(document(html, None)).await;
    assert_eq!(out["next"], serde_json::Value::Null);
}
