use bytes::Bytes;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;
use crate::Document;

async fn convert(html: &'static str) -> (String, String) {
    convert_bytes(html.as_bytes(), None).await
}

async fn convert_bytes(html: &[u8], charset: Option<&str>) -> (String, String) {
    let (text_sink, mut text_rx) = crate::interfaces::sink::sink();
    let (html_sink, mut html_rx) = crate::interfaces::sink::sink();
    let sinks = Sinks {
        text: Some(text_sink),
        html: Some(html_sink),
    };
    let page = DocumentPage::new(
        &Document {
            url: Url::parse("https://site.example/page").unwrap(),
            charset: charset.map(String::from),
            formats: Vec::new(),
            body: Bytes::copy_from_slice(html),
            snapshots: Vec::new(),
            pages: crate::page::pages::pages(),
            asked: crate::interfaces::asks::asked(),
            element_traces: crate::interfaces::asks::element_traces(),
            stop: Stop::new(CancellationToken::new()),
        },
        false,
    );
    // Sinks are bounded: drain them while the pass runs, as the uploaders do.
    let (done, text, html) = tokio::join!(run(&page, sinks), text_rx.collect(), html_rx.collect(),);
    done.unwrap();
    let text = String::from_utf8(text).unwrap();
    let html = String::from_utf8(html).unwrap();
    (text, html)
}

#[tokio::test]
async fn one_pass_produces_text_and_clean_html() {
    let (text, html) = convert(
        r#"<html><head><title>T</title><script>var a = "<p>no</p>";</script><style>p{}</style></head>
            <body onload="x()"><nav><a href="/home">Home</a></nav>
            <h1>Title &amp; more</h1><!-- note --><p style="c">First <b>bold</b> line.</p>
            <ul><li>one</li><li><a href="item?id=2#x">two</a></li></ul>
            <noscript><img src="t.gif"></noscript><footer>foot</footer></body></html>"#,
    )
    .await;
    assert_eq!(text, "Title & more\n\nFirst bold line.\n\none\ntwo\n");
    assert!(!html.contains("<script") && !html.contains("<style") && !html.contains("noscript"));
    assert!(!html.contains("onload") && !html.contains("style=") && !html.contains("note"));
    assert!(html.contains("<h1>Title &amp; more</h1>") && html.contains("<footer>foot</footer>"));
}

/// "Привет" in windows-1251.
const HELLO_1251: &[u8] = b"\xCF\xF0\xE8\xE2\xE5\xF2";

#[tokio::test]
async fn reads_the_document_by_the_charset_its_reply_named_and_writes_utf8() {
    let html = [
        br#"<html><head><meta charset="windows-1251"></head><body><p>"#.as_slice(),
        HELLO_1251,
        br#"</p><a href="/x">x</a></body></html>"#,
    ]
    .concat();
    for charset in [Some("windows-1251"), None] {
        let (text, html) = convert_bytes(&html, charset).await;
        assert_eq!(text, "Привет\n\nx\n", "{charset:?}");
        assert!(html.contains("<p>Привет</p>"), "{charset:?}");
        assert!(html.contains(r#"<meta charset="utf-8">"#), "{charset:?}");
    }
    // The reply's charset comes before the document's own.
    let (text, ..) = convert_bytes(&html, Some("utf-8")).await;
    assert_ne!(text, "Привет\n\nx\n");
}

#[tokio::test]
async fn a_declared_content_type_declares_utf8() {
    let html = [
        br#"<html><head><meta http-equiv="Content-Type" content="text/html; charset=windows-1251"></head><body><p>"#.as_slice(),
        HELLO_1251,
        b"</p></body></html>",
    ]
    .concat();
    let (_, html) = convert_bytes(&html, Some("windows-1251")).await;
    assert!(
        html.contains(r#"content="text/html; charset=utf-8""#),
        "{html}"
    );
    assert!(html.contains("<p>Привет</p>"));
}
