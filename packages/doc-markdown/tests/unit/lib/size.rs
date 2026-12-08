//! Deep and large pages: every walk is a loop.

use std::time::Instant;

use crate::support::{events, markdown};

const DEPTH: usize = 10_000;

fn nested(open: &str, close: &str, inner: &str) -> String {
    let mut html = String::with_capacity(DEPTH * (open.len() + close.len()) + inner.len());
    for _ in 0..DEPTH {
        html.push_str(open);
    }
    html.push_str(inner);
    for _ in 0..DEPTH {
        html.push_str(close);
    }
    html
}

#[test]
fn a_page_of_deeply_nested_blocks_converts() {
    assert_eq!(markdown(&nested("<div>", "</div>", "deep")), "deep");
}

#[test]
fn a_page_of_deeply_nested_blocks_with_words_at_each_level_converts() {
    let written = markdown(&nested("<div>w<section>", "</section></div>", "end"));
    assert_eq!(written.matches('w').count(), DEPTH);
    assert!(written.ends_with("w\n\nend"));
}

#[test]
fn a_heading_holding_deeply_nested_blocks_converts() {
    let inner = nested("<div>", "</div>", "Title</div><div>One</div><div>Two");
    assert_eq!(
        markdown(&format!("<h2><div>{inner}</div></h2>")),
        "## Title\n\nOne\n\nTwo"
    );
}

#[test]
fn a_page_of_deeply_nested_inline_elements_converts() {
    assert_eq!(markdown(&nested("<span>", "</span>", "deep")), "deep");
    assert_eq!(
        markdown(&nested("<span>", "</span>", "<a href=\"/x\">deep</a>")),
        "[deep](https://example.com/x)"
    );
}

#[test]
fn a_page_of_deeply_nested_marks_converts() {
    assert_eq!(
        markdown(&nested("<b><i>", "</i></b>", "deep")),
        "***deep***"
    );
}

#[test]
fn a_page_of_deeply_nested_lists_converts() {
    assert_eq!(
        markdown(&nested("<ul><li>", "</li></ul>", "deep")),
        "- deep"
    );
}

#[test]
fn a_page_of_deeply_nested_quotes_converts() {
    let written = markdown(&nested("<blockquote>", "</blockquote>", "deep"));
    assert_eq!(written, format!("{}deep", "> ".repeat(DEPTH)));
}

#[test]
fn a_page_deeply_nested_in_code_converts() {
    assert_eq!(
        markdown(&nested("<pre><span>", "</span></pre>", "deep")),
        "```\ndeep\n```"
    );
}

/// A page of about 2 MB: an article's sections, each with a heading, paragraphs with marks and
/// links, a list, an image, code and a table.
fn large_page() -> String {
    let mut html = String::from(
        "<!doctype html><html><head><title>Large</title></head><body><h1>Large page</h1>",
    );
    let mut section = 0;
    while html.len() < 2_000_000 {
        section += 1;
        html.push_str(&format!(
            "<section><h2>Section {section}</h2>\
             <p>Some <b>bold</b> words, <em>some</em> emphasis and a <a href=\"/s/{section}\">link</a>; \
             snake_case and 2*3 stay readable &amp; <code>inline code</code> too.</p>\
             <p>A second paragraph with <span>spans</span><a href=\"/a\">touching</a><a href=\"/b\">links</a> \
             and an image <img src=\"/img/{section}.png\" alt=\"Figure {section}\">.</p>\
             <ul><li>First point</li><li>Second <b>point</b><ol><li>Nested</li></ol></li></ul>\
             <pre><code class=\"language-rust\">fn section() -> u32 {{\n    {section}\n}}</code></pre>\
             <table><tr><th>Key</th><th>Value</th></tr><tr><td>section</td><td>{section}</td></tr></table>\
             <blockquote><p>A quote of section {section}.</p></blockquote><hr></section>"
        ));
    }
    html.push_str("</body></html>");
    html
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a conversion's own time, measured and printed: nothing waits on it"
)]
fn a_large_page_converts() {
    let html = large_page();
    let started = Instant::now();
    let written = markdown(&html);
    let took = started.elapsed();
    let sections = html.matches("<section>").count();
    eprintln!(
        "{} bytes of HTML, {sections} sections: {} bytes of Markdown in {took:?}",
        html.len(),
        written.len()
    );
    assert!(written.starts_with("# Large page\n\n## Section 1\n\nSome **bold** words"));
    assert_eq!(written.matches("\n## Section ").count(), sections);
    assert_eq!(
        events(&written)
            .iter()
            .filter(|event| event.starts_with("<code Fenced"))
            .count(),
        sections
    );
}
