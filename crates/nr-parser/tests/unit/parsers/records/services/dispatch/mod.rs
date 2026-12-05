use bytes::Bytes;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;

fn document(html: &'static str) -> Document {
    Document {
        url: Url::parse("https://example.com/list").unwrap(),
        charset: None,
        formats: vec![RECORDS.format],
        body: Bytes::from_static(html.as_bytes()),
        snapshots: Vec::new(),
        pages: crate::page::pages::pages(),
        asked: crate::interfaces::asks::asked(),
        element_traces: crate::interfaces::asks::element_traces(),
        stop: crate::Stop::new(CancellationToken::new()),
    }
}

#[tokio::test]
async fn writes_records_json_to_the_sink() {
    let item = "<li><a href='/p'>A product with a name</a><span class='price'>$1</span></li>";
    let html: &'static str = Box::leak(
        format!("<html><body><ul>{}</ul></body></html>", item.repeat(3)).into_boxed_str(),
    );
    let (sink, mut collected) = crate::interfaces::sink::sink();
    let page = DocumentPage::new(&document(html), false);
    // Sinks are bounded: drain while the conversion runs.
    let (done, bytes) = tokio::join!(
        run(
            document(html),
            &page,
            Sinks {
                records: Some(sink)
            }
        ),
        collected.collect()
    );
    done.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["lists"][0]["records"].as_array().unwrap().len(), 3);
    assert_eq!(
        json["lists"][0]["records"][0]["link"]["url"],
        "https://example.com/p"
    );
}

#[tokio::test]
async fn reads_a_document_by_the_charset_its_reply_named() {
    // "Товар с длинным именем" in windows-1251.
    let name: &[u8] =
        b"\xD2\xEE\xE2\xE0\xF0 \xF1 \xE4\xEB\xE8\xED\xED\xFB\xEC \xE8\xEC\xE5\xED\xE5\xEC";
    let item = [
        b"<li><a href='/p'>".as_slice(),
        name,
        b"</a><span class='price'>$1</span></li>",
    ]
    .concat();
    let html = [
        b"<html><body><ul>".as_slice(),
        &item.repeat(3),
        b"</ul></body></html>",
    ]
    .concat();
    for (charset, read) in [(Some("windows-1251"), true), (None, false)] {
        let (sink, mut collected) = crate::interfaces::sink::sink();
        let doc = Document {
            charset: charset.map(String::from),
            body: Bytes::from(html.clone()),
            ..document("")
        };
        let page = DocumentPage::new(&doc, false);
        let (done, bytes) = tokio::join!(
            run(
                doc,
                &page,
                Sinks {
                    records: Some(sink)
                }
            ),
            collected.collect()
        );
        done.unwrap();
        let json = String::from_utf8(bytes.clone()).unwrap();
        assert_eq!(json.contains("Товар с длинным именем"), read, "{charset:?}");
    }
}
