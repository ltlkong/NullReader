//! What the tests share: a page converted, and Markdown read back as CommonMark.

use doc_markdown::{KeepAll, LeaveOut, Options, ParseOptions, ParsedPage, convert};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use url::Url;

/// The address the test pages are at.
pub(crate) const PAGE: &str = "https://example.com/dir/page.html";

/// A page's Markdown, every element kept.
pub(crate) fn markdown(html: &str) -> String {
    markdown_with(html.as_bytes(), None, &Options::default(), &mut KeepAll)
}

/// A page's text at an address, parsed once.
pub(crate) fn parsed(html: &str, url: &str) -> ParsedPage {
    let url = Url::parse(url).expect("an address");
    ParsedPage::parse(html, Some(&url), &ParseOptions::default())
        .expect("a parse that runs to its end")
}

/// The Markdown of a page at an address, every element kept.
pub(crate) fn markdown_at(html: &str, url: &str) -> String {
    convert(&parsed(html, url), &Options::default(), &mut KeepAll)
        .expect("a conversion that runs to its end")
}

/// A page's Markdown, its bytes read by a charset as its reply named it, with options and a caller.
pub(crate) fn markdown_with(
    html: &[u8],
    charset: Option<&str>,
    options: &Options<'_>,
    caller: &mut dyn LeaveOut,
) -> String {
    let text = html_encoding::decode(html, charset);
    convert(&parsed(&text, PAGE), options, caller).expect("a conversion that runs to its end")
}

/// The Markdown of a `tests/fixtures/` page at its address, every element kept.
pub(crate) fn fixture(name: &str, url: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let html = std::fs::read(&path).expect("a fixture");
    let text = html_encoding::decode(&html, None);
    markdown_at(&text, url)
}

/// The events CommonMark reads Markdown as, one line each, runs of text joined.
pub(crate) fn events(markdown: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for event in Parser::new(markdown) {
        let line = match event {
            Event::Start(tag) => format!("<{}>", start_name(&tag)),
            Event::End(tag) => format!("</{}>", end_name(tag)),
            Event::Text(text) => {
                if let Some(last) = out.last_mut().filter(|last| last.starts_with("text:")) {
                    last.push_str(&text);
                    continue;
                }
                format!("text:{text}")
            }
            Event::Code(code) => format!("code:{code}"),
            Event::Html(html) | Event::InlineHtml(html) => format!("html:{html}"),
            Event::SoftBreak => "soft".to_string(),
            Event::HardBreak => "hard".to_string(),
            Event::Rule => "rule".to_string(),
            other => format!("{other:?}"),
        };
        out.push(line);
    }
    out
}

fn start_name(tag: &Tag<'_>) -> String {
    match tag {
        Tag::Paragraph => "p".into(),
        Tag::Heading { level, .. } => format!("{level}"),
        Tag::BlockQuote(_) => "quote".into(),
        Tag::CodeBlock(kind) => format!("code {kind:?}"),
        Tag::List(start) => format!("list {start:?}"),
        Tag::Item => "li".into(),
        Tag::Emphasis => "em".into(),
        Tag::Strong => "strong".into(),
        Tag::Link { dest_url, .. } => format!("a {dest_url}"),
        Tag::Image { dest_url, .. } => format!("img {dest_url}"),
        other => format!("{other:?}"),
    }
}

fn end_name(tag: TagEnd) -> String {
    match tag {
        TagEnd::Paragraph => "p".into(),
        TagEnd::Heading(level) => format!("{level}"),
        TagEnd::BlockQuote(_) => "quote".into(),
        TagEnd::CodeBlock => "code".into(),
        TagEnd::List(_) => "list".into(),
        TagEnd::Item => "li".into(),
        TagEnd::Emphasis => "em".into(),
        TagEnd::Strong => "strong".into(),
        TagEnd::Link => "a".into(),
        TagEnd::Image => "img".into(),
        other => format!("{other:?}"),
    }
}

/// The text CommonMark reads in Markdown, without its syntax: each block's on a line.
pub(crate) fn read_text(markdown: &str) -> String {
    let mut out = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Text(text) | Event::Code(text) => out.push_str(&text),
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock,
            ) => out.push('\n'),
            _ => {}
        }
    }
    out
}
