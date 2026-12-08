//! What the Markdown parser makes, and of which kinds of file; a page's `markdown` and `html`.

use bytes::Bytes;
use doc_markdown::DocumentKind;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;
use crate::{Document, DocumentPage, Pages, Stop};

/// The kinds of file `format` is made of.
fn made_of(format: &FormatSpec) -> Vec<&'static str> {
    MarkdownParser
        .makes()
        .iter()
        .find(|made| made.format == *format)
        .map_or_default(|made| made.of.iter().map(ContentKind::as_str).collect())
}

#[test]
fn markdown_is_made_of_a_page_every_document_json_text_and_markdown() {
    let of = made_of(&MARKDOWN);
    for kind in ["html", "json", "text", "md"] {
        assert!(of.contains(&kind), "markdown of {kind}");
    }
    for kind in DocumentKind::ALL {
        assert!(of.contains(&kind.extension()), "markdown of {kind:?}");
    }
    for kind in ["xml", "image", "other"] {
        assert!(!of.contains(&kind), "no markdown of {kind}");
    }
}

#[test]
fn html_is_made_of_a_page_alone() {
    assert_eq!(made_of(&HTML), ["html"]);
}

/// The `html` of the page `html`, with the page side `pages`.
async fn shown(html: &[u8], charset: Option<&str>, pages: Pages) -> String {
    let (sink, mut written) = crate::interfaces::sink::sink();
    let page = DocumentPage::new(
        &Document {
            url: Some(Url::parse("https://site.example/page").unwrap()),
            kind: nr_shared::model::ContentKind::from_static("html"),
            charset: charset.map(String::from),
            formats: Vec::new(),
            body: Bytes::copy_from_slice(html),
            snapshots: Vec::new(),
            sheets: Vec::new(),
            pages,
            asked: crate::interfaces::asks::asked(),
            element_traces: crate::interfaces::asks::element_traces(),
            stop: Stop::new(CancellationToken::new()),
        },
        false,
    );
    // Sinks are bounded: drain it while the page is written, as the uploaders do.
    let (done, html) = tokio::join!(page_html(&page, sink), written.collect());
    done.unwrap();
    String::from_utf8(html).unwrap()
}

#[tokio::test]
async fn the_whole_page_as_it_shows_with_its_frame_and_notices() {
    let html = shown(
        br#"<html><head><title>T</title><script>var a = "<p>no</p>";</script>
            <style>.folded{display:none}</style></head>
            <body onload="x()"><nav><a href="/home">Home</a></nav>
            <main><h1>Title &amp; more</h1><!-- note --><p style="c">First <b>bold</b> line.</p>
            <p class="folded">Hidden by its style.</p><p hidden>Hidden by its markup.</p>
            <div class="cookie-notice">We use cookies.</div></main>
            <noscript><img src="t.gif"></noscript><footer>foot</footer></body></html>"#,
        None,
        crate::page::pages::pages_with_list("##.cookie-notice"),
    )
    .await;
    for kept in [
        "<title>T</title>",
        r#"<nav><a href="/home">Home</a></nav>"#,
        "<h1>Title &amp; more</h1>",
        "<p>First <b>bold</b> line.</p>",
        r#"<div class="cookie-notice">We use cookies.</div>"#,
        "<footer>foot</footer>",
    ] {
        assert!(html.contains(kept), "{kept} in {html}");
    }
    for left_out in [
        "<script",
        "<style",
        "noscript",
        "onload",
        "style=",
        "note",
        "Hidden by",
    ] {
        assert!(!html.contains(left_out), "{left_out} in {html}");
    }
}

#[tokio::test]
async fn a_frame_read_in_is_written_in_its_iframes_place() {
    let html = shown(
        br#"<p>Main</p><iframe src="/remote"></iframe>
        <iframe src="/live" sandbox="allow-scripts" srcdoc="&lt;style&gt;.mobile{display:none}&lt;/style&gt;
        &lt;script&gt;gone()&lt;/script&gt;&lt;table&gt;&lt;tr&gt;&lt;td onclick='gone()'&gt;A &amp;amp; B&lt;/td&gt;&lt;/tr&gt;&lt;/table&gt;"></iframe>"#,
        None,
        crate::page::pages::pages(),
    )
    .await;
    assert!(!html.contains("<iframe"), "{html}");
    assert!(html.contains("<td>A &amp; B</td>"), "{html}");
    assert!(!html.contains("gone"), "{html}");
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
        let html = shown(&html, charset, crate::page::pages::pages()).await;
        assert!(html.contains("<p>Привет</p>"), "{charset:?}");
        assert!(html.contains(r#"<meta charset="utf-8">"#), "{charset:?}");
    }
    // The reply's charset comes before the document's own.
    assert!(
        !shown(&html, Some("utf-8"), crate::page::pages::pages())
            .await
            .contains("<p>Привет</p>")
    );
}

#[tokio::test]
async fn a_declared_content_type_declares_utf8() {
    let html = [
        br#"<html><head><meta http-equiv="Content-Type" content="text/html; charset=windows-1251"></head><body><p>"#.as_slice(),
        HELLO_1251,
        b"</p></body></html>",
    ]
    .concat();
    let html = shown(&html, Some("windows-1251"), crate::page::pages::pages()).await;
    assert!(
        html.contains(r#"content="text/html; charset=utf-8""#),
        "{html}"
    );
    assert!(html.contains("<p>Привет</p>"));
}

/// The `markdown` of `html`, with the page side `pages`.
async fn converted(html: &[u8], charset: Option<&str>, pages: Pages) -> String {
    let (sink, mut written) = crate::interfaces::sink::sink();
    let doc = Document {
        url: Some(Url::parse("https://site.example/page").unwrap()),
        kind: nr_shared::model::ContentKind::from_static("html"),
        charset: charset.map(String::from),
        formats: Vec::new(),
        body: Bytes::copy_from_slice(html),
        snapshots: Vec::new(),
        sheets: Vec::new(),
        pages: pages.clone(),
        asked: crate::interfaces::asks::asked(),
        element_traces: crate::interfaces::asks::element_traces(),
        stop: Stop::new(CancellationToken::new()),
    };
    let page = DocumentPage::new(&doc, false);
    // The sink is bounded: drain it while the conversion runs, as the uploaders do.
    let (done, markdown) = tokio::join!(page_markdown(&page, pages, sink), written.collect());
    done.unwrap();
    String::from_utf8(markdown).unwrap()
}

#[tokio::test]
async fn the_markdown_leaves_out_what_the_page_does_not_show_its_frame_and_its_notices() {
    let html = br#"<html><head><title>T</title><script>var a = "<p>no</p>";</script>
        <style>.folded{display:none}</style></head>
        <body><nav><a href="/home">Home</a> <a href="/about">About</a></nav>
        <main><h1>Title &amp; more</h1><!-- note --><p>First <b>bold</b> <a href="/x">line</a>.</p>
        <p class="folded">Hidden by its style.</p><p hidden>Hidden by its markup.</p>
        <div class="cookie-notice">We use cookies.</div>
        <ul><li>one</li><li><a href="item?id=2#x">two</a></li></ul></main>
        <footer><a href="/terms">Terms</a></footer></body></html>"#;
    let markdown = converted(
        html,
        None,
        crate::page::pages::pages_with_list("##.cookie-notice"),
    )
    .await;
    assert!(markdown.starts_with("---\n"), "{markdown}");
    assert!(markdown.contains("Title & more"), "{markdown}");
    for gone in ["Hidden by", "cookies", "Home", "Terms", "no</p>", "note"] {
        assert!(!markdown.contains(gone), "{gone} in {markdown}");
    }
}

#[tokio::test]
async fn reads_the_document_by_the_charset_its_reply_named() {
    let html = [
        br#"<html><head><meta charset="windows-1251"></head><body><p>"#.as_slice(),
        HELLO_1251,
        b"</p></body></html>",
    ]
    .concat();
    for charset in [Some("windows-1251"), None] {
        let markdown = converted(&html, charset, crate::page::pages::pages()).await;
        assert!(markdown.contains("Привет"), "{charset:?}: {markdown}");
    }
    // The reply's charset comes before the document's own.
    let markdown = converted(&html, Some("utf-8"), crate::page::pages::pages()).await;
    assert!(!markdown.contains("Привет"), "{markdown}");
}
