//! Cards: a page's repeated items written as list items, each card's lines one under another.

use crate::support::{fixture, markdown};

/// Results with linked titles become list items.
#[test]
fn results_with_linked_titles_are_list_items() {
    let written = fixture(
        "local.test-card-lists.html",
        "https://local.test/card-lists",
    );
    for part in [
        "- **[First title](https://local.test/page-1)**\\\n  example.test › first\\\n  First is described here in a sentence.\n- **[Second title]",
        "\n\n## Quick answer\n\nAn answer box among the results.\n\nIt links to no page of its own.\n\n- **[Third title]",
        "## Background\n\nThe first section of an article.",
        "## Method",
    ] {
        assert!(written.contains(part), "{part:?} in:\n{written}");
    }
    for part in ["- **Quick answer", "- **Background", "sentence.example"] {
        assert!(!written.contains(part), "{part:?} in:\n{written}");
    }
}

/// A shop's tiles, a picture, a name and a price each and no title among them, are all cards.
#[test]
fn items_that_are_all_cards_are_list_items() {
    let tile = |n: u32| {
        format!(
            "<div class=\"tile\"><a href=\"/p{n}\"><img alt=\"Mug {n}\" src=\"/m{n}.jpg\"></a>\
             <div>Mug number {n}</div><div>{n}.50 dollars</div></div>"
        )
    };
    let written = markdown(&format!(
        "<h2>Mugs</h2><div class=\"grid\">{}{}{}</div>",
        tile(1),
        tile(2),
        tile(3)
    ));
    assert!(
        written.contains(
            "- [![Mug 1](https://example.com/m1.jpg)](https://example.com/p1)\\\n  Mug number 1\\\n  1.50 dollars\n- [![Mug 2]"
        ),
        "{written}"
    );
}

/// A card's title in a link around its heading is one of its lines, in bold, like the label over it
/// and the link under it.
#[test]
fn a_heading_in_a_link_is_a_bold_line() {
    let card = |n: u32| {
        format!(
            "<div class=\"card\"><a href=\"/a{n}\"><img alt=\"Picture {n}\" src=\"/p{n}.jpg\"></a>\
             <div><div><span>In-Depth</span></div><a class=\"block\" href=\"/a{n}\"><h3>Title {n}</h3></a>\
             <div><a href=\"/a{n}\">{n} Min Read</a><div><button></button></div></div></div></div>"
        )
    };
    let written = markdown(&format!(
        "<h2>Stories</h2><div class=\"row\">{}{}{}</div>",
        card(1),
        card(2),
        card(3)
    ));
    assert!(
        written.contains(
            "- [![Picture 1](https://example.com/p1.jpg)](https://example.com/a1)\\\n  In-Depth\\\n  \
             **[Title 1](https://example.com/a1)**\\\n  [1 Min Read](https://example.com/a1)\n- "
        ),
        "{written}"
    );
}

/// Items a page lists already, or lays in a table, are no cards of ours.
#[test]
fn items_in_a_list_or_a_table_are_left_as_they_are() {
    let result = |n: u32| {
        format!(
            "<h3><a href=\"/r{n}\">Result {n}</a></h3><div>Site {n}</div><div>About result {n}.</div>"
        )
    };
    let in_list = markdown(&format!(
        "<ul><li>{}</li><li>{}</li><li>{}</li></ul>",
        result(1),
        result(2),
        result(3)
    ));
    assert!(!in_list.contains("\\\n  Site 1"), "{in_list}");
    let in_table = markdown(&format!(
        "<table><tr><td><div class=\"r\">{}</div><div class=\"r\">{}</div><div class=\"r\">{}</div></td><td>Side</td></tr></table>",
        result(1),
        result(2),
        result(3)
    ));
    assert!(!in_table.contains("Site 1\\\n"), "{in_table}");
}

/// A card's title alone in a box of its own is a line in bold too, under the picture's link beside
/// it.
#[test]
fn a_title_alone_in_its_box_is_a_bold_line() {
    let card = |n: u32| {
        format!(
            "<div class=\"card\"><figure><a href=\"/s{n}\">View story {n}</a><img alt=\"Cover {n}\" src=\"/c{n}.jpg\"></figure>\
             <div><h3><a href=\"/s{n}\">Story {n}</a></h3></div></div>"
        )
    };
    let written = markdown(&format!(
        "<h2>More stories</h2><div class=\"grid\">{}{}{}</div>",
        card(1),
        card(2),
        card(3)
    ));
    assert!(
        written.contains(
            "- [View story 1](https://example.com/s1) ![Cover 1](https://example.com/c1.jpg)\\\n  \
             **[Story 1](https://example.com/s1)**\n- "
        ),
        "{written}"
    );
}
