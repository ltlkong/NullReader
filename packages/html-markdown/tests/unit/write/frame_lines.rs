//! The lines of short links at the Markdown's ends, left out as the page's frame when the caller
//! asks (`LeaveOut::frame_lines`).

use crate::support::markdown_with;
use html_markdown::{Element, FrameLines, LeaveOut, Options, Reason};

/// Measured reference values.
const FRAME: FrameLines = FrameLines {
    line_most_links: 12,
    link_most_characters: 24,
    link_most_words: 4,
    most_links: 24,
};

/// A caller that keeps every element and leaves out the frame's lines.
struct Unframed(Option<FrameLines>);

impl LeaveOut for Unframed {
    fn leave_out(&mut self, _element: Element<'_>) -> Option<Reason> {
        None
    }

    fn frame_lines(&mut self) -> Option<FrameLines> {
        self.0
    }
}

fn unframed(html: &str) -> String {
    markdown_with(
        html.as_bytes(),
        None,
        &Options::default(),
        &mut Unframed(Some(FRAME)),
    )
}

const MENU: &str = "<div><a href=\"/\">Home</a> | <a href=\"/new\">new</a> | \
                    <a href=\"/past\">past</a></div>";
const FOOTER: &str = "<div><a href=\"/faq\">FAQ</a> · <a href=\"/contact\">Contact</a></div>";

#[test]
fn the_lines_of_short_links_at_both_ends_go() {
    let html =
        format!("{MENU}<p>A story worth reading, with <a href=\"/a\">a link</a>.</p>{FOOTER}");
    assert_eq!(
        unframed(&html),
        "A story worth reading, with [a link](https://example.com/a)."
    );
}

#[test]
fn nothing_goes_unless_the_caller_asks() {
    let html = format!("{MENU}<p>Words.</p>");
    let mut caller = Unframed(None);
    let markdown = markdown_with(html.as_bytes(), None, &Options::default(), &mut caller);
    assert!(markdown.starts_with("[Home]"), "{markdown}");
}

#[test]
fn a_line_between_paragraphs_of_words_stays() {
    let html = format!("<p>First words.</p>{MENU}<p>Last words.</p>");
    assert!(unframed(&html).contains("[past]"));
}

#[test]
fn a_page_of_nothing_but_such_lines_keeps_them() {
    let html = format!("{MENU}{FOOTER}");
    assert!(unframed(&html).contains("[Home]") && unframed(&html).contains("[FAQ]"));
}

#[test]
fn a_long_name_a_label_or_a_breadcrumb_keeps_the_line() {
    let long = "<div><a href=\"/x\">How we rebuilt the whole thing</a></div><p>Words.</p>";
    assert!(unframed(long).starts_with("[How we"));
    let label = "<div>Tags: <a href=\"/t\">rust</a></div><p>Words.</p>";
    assert!(unframed(label).starts_with("Tags:"));
    let crumbs = "<div><a href=\"/\">Home</a> › <a href=\"/docs\">Docs</a></div><p>Words.</p>";
    assert!(unframed(crumbs).starts_with("[Home]"));
}

#[test]
fn a_picture_that_is_no_link_keeps_the_line() {
    let html = "<div><img src=\"/a.png\" alt=\"Team\"> <a href=\"/\">Home</a></div><p>Words.</p>";
    assert!(unframed(html).starts_with("![Team]"));
}

#[test]
fn a_linked_logo_is_the_frame() {
    let html = "<div><a href=\"/\"><img src=\"/logo.png\" alt=\"Acme\"></a> <a href=\"/login\">login</a></div>\
                <p>Words.</p>";
    assert_eq!(unframed(html), "Words.");
}

#[test]
fn a_heading_ends_the_run() {
    let html = format!("<h1>Title</h1>{MENU}<p>Words.</p>");
    assert!(unframed(&html).contains("[Home]"));
}

#[test]
#[expect(
    clippy::format_collect,
    reason = "a test's page, built once from formatted parts"
)]
fn an_end_holding_more_links_than_a_frame_is_kept_whole() {
    let states: String = (0..25)
        .map(|n| format!("<div><a href=\"/s{n}\">State {n}</a></div>"))
        .collect();
    let html = format!("<p>Words.</p>{states}");
    assert!(unframed(&html).contains("[State 24]"));
}

#[test]
#[expect(
    clippy::format_collect,
    reason = "a test's page, built once from formatted parts"
)]
fn a_line_of_more_links_than_a_line_holds_is_kept() {
    let links: String = (0..13)
        .map(|n| format!("<a href=\"/s{n}\">S{n}</a> "))
        .collect();
    let html = format!("<p>Words.</p><div>{links}</div>");
    assert!(unframed(&html).contains("[S12]"));
}
