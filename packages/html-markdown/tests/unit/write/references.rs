//! Links by reference (`Links::Reference`).

use crate::support::{events, markdown, markdown_with, read_text};
use html_markdown::{Element, FrameLines, KeepAll, LeaveOut, Links, Options, Reason};

const BY_REFERENCE: Options<'static> = Options {
    leave_out: None,
    links: Links::Reference,
    glance: false,
    stop: None,
};

fn by_reference(html: &str) -> String {
    markdown_with(html.as_bytes(), None, &BY_REFERENCE, &mut KeepAll)
}

/// The links and images CommonMark reads, with their addresses.
fn targets(markdown: &str) -> Vec<String> {
    events(markdown)
        .into_iter()
        .filter(|event| event.starts_with("<a ") || event.starts_with("<img "))
        .collect()
}

#[test]
fn links_name_their_addresses_by_number_listed_after_a_rule() {
    let written = by_reference("<p>See <a href=\"/a\">one</a> and <a href=\"/b\">two</a>.</p>");
    assert_eq!(
        written,
        "See [one][1] and [two][2].\n\n---\n\n\
         [1]: https://example.com/a\n\
         [2]: https://example.com/b"
    );
    assert_eq!(
        targets(&written),
        ["<a https://example.com/a>", "<a https://example.com/b>"]
    );
    assert_eq!(read_text(&written), "See one and two.\n");
}

#[test]
fn an_address_named_again_keeps_its_number() {
    let written = by_reference(
        "<p><a href=\"/a\">first</a> <a href=\"/b\">second</a> <a href=\"/a\">again</a></p>",
    );
    assert_eq!(
        written,
        "[first][1] [second][2] [again][1]\n\n---\n\n\
         [1]: https://example.com/a\n\
         [2]: https://example.com/b"
    );
}

#[test]
fn images_are_listed_with_the_links_alt_text_or_none() {
    let written = by_reference(
        "<p><img src=\"/cat.png\" alt=\"A cat\"> and <img src=\"/dog.png\" width=\"300\"></p>",
    );
    assert_eq!(
        written,
        "![A cat][1] and ![][2]\n\n---\n\n\
         [1]: https://example.com/cat.png\n\
         [2]: https://example.com/dog.png"
    );
    assert_eq!(
        targets(&written),
        [
            "<img https://example.com/cat.png>",
            "<img https://example.com/dog.png>"
        ]
    );
}

#[test]
fn numbers_follow_the_order_the_text_names_them() {
    let written = by_reference(
        "<p><a href=\"/home\"><img src=\"/logo.png\" alt=\"Logo\"></a> <a href=\"/logo.png\">it</a></p>",
    );
    assert_eq!(
        written,
        "[![Logo][1]][2] [it][1]\n\n---\n\n\
         [1]: https://example.com/logo.png\n\
         [2]: https://example.com/home"
    );
    assert_eq!(
        targets(&written),
        [
            "<a https://example.com/home>",
            "<img https://example.com/logo.png>",
            "<a https://example.com/logo.png>"
        ]
    );
}

#[test]
fn links_in_headings_lists_quotes_and_tables_are_listed_alike() {
    let written = by_reference(
        "<h1><a href=\"/t\">Title</a></h1>\
         <ul><li><a href=\"/i\">item</a><ul><li><a href=\"/n\">nested</a></li></ul></li></ul>\
         <blockquote><p>a <a href=\"/q\">quote</a>\
         <br>and a <a href=\"/t\">line</a></p></blockquote>\
         <table><tr><td><a href=\"/c\">cell</a></td></tr></table>",
    );
    assert_eq!(
        written,
        "# [Title][1]\n\n\
         - [item][2]\n  - [nested][3]\n\n\
         > a [quote][4]\\\n> and a [line][1]\n\n\
         [cell][5]\n\n---\n\n\
         [1]: https://example.com/t\n\
         [2]: https://example.com/i\n\
         [3]: https://example.com/n\n\
         [4]: https://example.com/q\n\
         [5]: https://example.com/c"
    );
    assert_eq!(
        targets(&written),
        [
            "<a https://example.com/t>",
            "<a https://example.com/i>",
            "<a https://example.com/n>",
            "<a https://example.com/q>",
            "<a https://example.com/t>",
            "<a https://example.com/c>"
        ]
    );
}

#[test]
fn a_number_in_brackets_in_the_text_is_escaped_where_it_would_name_one() {
    let written = by_reference(
        "<p>As shown [1], [ 2 ] and [x]; <a href=\"/a\">see</a> [1][2]</p>\
         <p><a href=\"/b\">[1] in a link</a></p>",
    );
    assert_eq!(
        written,
        "As shown \\[1], \\[ 2 ] and [x]; [see][1] \\[1]\\[2]\n\n\
         [\\[1\\] in a link][2]\n\n---\n\n\
         [1]: https://example.com/a\n\
         [2]: https://example.com/b"
    );
    assert_eq!(
        read_text(&written),
        "As shown [1], [ 2 ] and [x]; see [1][2]\n[1] in a link\n"
    );
    assert_eq!(
        targets(&written),
        ["<a https://example.com/a>", "<a https://example.com/b>"]
    );
}

#[test]
fn addresses_are_written_as_destinations() {
    let written = by_reference("<p><a href=\"/a b/(c\">odd</a></p>");
    assert_eq!(
        written,
        "[odd][1]\n\n---\n\n[1]: https://example.com/a%20b/\\(c"
    );
    assert_eq!(targets(&written), ["<a https://example.com/a%20b/(c>"]);
}

#[test]
fn a_page_with_no_address_lists_none() {
    assert_eq!(by_reference("<p>Only words.</p>"), "Only words.");
}

#[test]
fn addresses_are_in_place_by_default() {
    assert_eq!(
        markdown("<p><a href=\"/a\">one</a> [1]</p>"),
        "[one](https://example.com/a) [1]"
    );
}

/// A caller that keeps every element and leaves out the frame's lines.
struct Unframed;

impl LeaveOut for Unframed {
    fn leave_out(&mut self, _element: Element<'_>) -> Option<Reason> {
        None
    }

    fn frame_lines(&mut self) -> Option<FrameLines> {
        Some(FrameLines {
            line_most_links: 12,
            link_most_characters: 24,
            link_most_words: 4,
            most_links: 24,
        })
    }
}

#[test]
fn only_the_addresses_left_after_the_frames_lines_are_listed() {
    let html = "<div><a href=\"/\">Home</a> | <a href=\"/a\">news</a></div>\
                <p>A story about <a href=\"/a\">the news</a> and <a href=\"/s\">more</a>.</p>\
                <div><a href=\"/faq\">FAQ</a> · <a href=\"/s\">More</a></div>";
    let written = markdown_with(html.as_bytes(), None, &BY_REFERENCE, &mut Unframed);
    assert_eq!(
        written,
        "A story about [the news][1] and [more][2].\n\n---\n\n\
         [1]: https://example.com/a\n\
         [2]: https://example.com/s"
    );
}
