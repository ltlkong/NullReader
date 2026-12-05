//! Words and their marks: emphasis and strong with spaces outside their marks, `sup` and `sub` as
//! tags, links, line breaks, quotes and rules.

use crate::support::{events, markdown};

#[test]
fn emphasis_and_strong_are_marked() {
    let written = markdown("<p><em>one</em> <i>two</i> <strong>three</strong> <b>four</b></p>");
    assert_eq!(written, "*one* *two* **three** **four**");
    assert_eq!(
        events(&written),
        [
            "<p>",
            "<em>",
            "text:one",
            "</em>",
            "text: ",
            "<em>",
            "text:two",
            "</em>",
            "text: ",
            "<strong>",
            "text:three",
            "</strong>",
            "text: ",
            "<strong>",
            "text:four",
            "</strong>",
            "</p>"
        ]
    );
}

#[test]
fn spaces_at_the_edges_of_a_mark_go_outside_it() {
    let written = markdown("<p>a<b> bold </b>b<em>\u{20}it</em></p>");
    assert_eq!(written, "a **bold** b *it*");
    assert_eq!(events(&written)[1..4], ["text:a ", "<strong>", "text:bold"]);
}

#[test]
fn a_mark_around_no_words_is_none() {
    assert_eq!(
        markdown("<p>a<b> </b>b<em></em>c <strong><img src=\"/x.png\" width=\"8\"></strong> d</p>"),
        "a bc d"
    );
}

#[test]
fn a_mark_inside_the_same_mark_is_written_once() {
    assert_eq!(
        markdown("<p><b>a <strong>b</strong> c</b></p>"),
        "**a b c**"
    );
}

#[test]
fn touching_marks_of_one_kind_are_one() {
    assert_eq!(
        markdown("<p><b>Hello</b><b>World</b></p>"),
        "**HelloWorld**"
    );
}

#[test]
fn emphasis_markdown_would_not_read_is_written_without_marks() {
    let written = markdown("<p><b>\"quoted\"</b>word and <em>x</em></p>");
    assert_eq!(written, "\"quoted\"word and *x*");
    assert_eq!(
        events(&written),
        [
            "<p>",
            "text:\"quoted\"word and ",
            "<em>",
            "text:x",
            "</em>",
            "</p>"
        ]
    );
}

#[test]
fn a_mark_around_blocks_is_their_words() {
    assert_eq!(markdown("<b><p>One</p><p>Two</p></b>"), "One\n\nTwo");
}

#[test]
fn sup_and_sub_are_kept_as_tags() {
    let written = markdown("<p>E = mc<sup>2</sup> and H<sub>2</sub>O</p>");
    assert_eq!(written, "E = mc<sup>2</sup> and H<sub>2</sub>O");
    assert_eq!(events(&written)[2], "html:<sup>");
}

#[test]
fn a_link_is_written_with_its_address() {
    let written = markdown(
        "<p>See <a href=\"/docs?a=1&amp;b=2#part\" title=\"Docs\">the <b>docs</b></a>.</p>",
    );
    assert_eq!(
        written,
        "See [the **docs**](https://example.com/docs?a=1&b=2#part)."
    );
    assert_eq!(
        events(&written)[2],
        "<a https://example.com/docs?a=1&b=2#part>"
    );
}

#[test]
fn a_link_address_is_written_so_markdown_reads_it_back() {
    let written = markdown(
        "<p><a href=\"/a(b\">One</a> <a href=\"/a b\">Two</a> <a href=\"/a\\b\">Three</a></p>",
    );
    let links: Vec<String> = events(&written)
        .into_iter()
        .filter(|event| event.starts_with("<a "))
        .collect();
    assert_eq!(
        links,
        [
            "<a https://example.com/a(b>",
            "<a https://example.com/a%20b>",
            "<a https://example.com/a/b>"
        ]
    );
}

#[test]
fn a_line_break_ends_a_line() {
    let written = markdown("<p>One<br>Two<br><br><br>Three<br></p><p><br>Four</p>");
    assert_eq!(written, "One\\\nTwo\\\nThree\n\nFour");
    assert_eq!(
        events(&written)
            .iter()
            .filter(|event| *event == "hard")
            .count(),
        2
    );
}

#[test]
fn a_line_break_in_a_link_is_a_space() {
    assert_eq!(
        markdown("<p><a href=\"/x\">One<br>Two</a></p>"),
        "[One Two](https://example.com/x)"
    );
}

#[test]
fn a_quote_is_marked_on_each_line() {
    let written = markdown(
        "<blockquote><p>One</p><p>Two<br>Three</p><blockquote>Inner</blockquote></blockquote>",
    );
    assert_eq!(written, "> One\n>\n> Two\\\n> Three\n>\n> > Inner");
    assert_eq!(
        events(&written)
            .iter()
            .filter(|event| *event == "<quote>")
            .count(),
        2
    );
}

#[test]
fn a_rule_is_written_apart() {
    let written = markdown("<p>Above</p><hr><p>Below</p>");
    assert_eq!(written, "Above\n\n---\n\nBelow");
    assert_eq!(events(&written)[3], "rule");
}
