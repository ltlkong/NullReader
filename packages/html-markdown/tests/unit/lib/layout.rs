//! What the page's own style says of how its elements are laid out, read without a layout.

use crate::support::{fixture, markdown};

fn contains_all(written: &str, parts: &[&str]) {
    for part in parts {
        assert!(written.contains(part), "{part:?} in:\n{written}");
    }
}

fn lacks_all(written: &str, parts: &[&str]) {
    for part in parts {
        assert!(!written.contains(part), "{part:?} not in:\n{written}");
    }
}

/// An inline flex badge, touching inline blocks and flex items are separate boxes, spaced from what
/// they touch.
#[test]
fn boxes_the_style_draws_are_set_apart_from_what_they_touch() {
    let written = fixture(
        "local.test-inline-blocks.html",
        "https://local.test/inline-blocks",
    );
    contains_all(
        &written,
        &[
            "# Inline blocks apart",
            "Left block Right block",
            "A paragraph in a boxless wrapper.",
            "中文段落里有一个[链接](https://local.test/x)在中间",
            "Save · Share",
        ],
    );
    lacks_all(&written, &["blocksapart"]);
}

/// A button, custom element or image in a line is separate, spaced where its words meet letters or
/// follow a clause end.
#[test]
fn a_thing_in_a_line_is_set_apart_where_its_words_meet_others() {
    let written = fixture(
        "local.test-things-in-line.html",
        "https://local.test/things-in-line",
    );
    contains_all(
        &written,
        &[
            "Left of the chance Right of the chance",
            "Press Share. Or Save, Keep it.",
            "中文字句",
            "any time. Sign up",
            "Customer Review A fun project!",
            "YouTube and McDonald",
            "Sale price $230.30 and US$5",
        ],
    );
    lacks_all(&written, &["中文 字", "Share .", "Save ,"]);
    let written = fixture(
        "local.test-controls-in-line.html",
        "https://local.test/controls-in-line",
    );
    contains_all(&written, &["Open commit details pending"]);
    lacks_all(&written, &["detailspending"]);
}

/// A form's fields beside their labels stand one to a line.
#[test]
fn a_form_field_breaks_its_line_but_in_a_sentence() {
    let written = fixture(
        "local.test-things-in-line.html",
        "https://local.test/things-in-line",
    );
    contains_all(&written, &["Your name\n\nWork email"]);
    lacks_all(&written, &["Your name Work email"]);
    assert_eq!(
        markdown("<p>Sort by <select><option>Price</option></select> now</p>"),
        "Sort by Price now"
    );
}

/// Items a flex row, grid or floats set side by side, one line's worth together, are one line.
#[test]
fn rows_the_style_lays_out_are_read_as_lines() {
    let written = fixture(
        "local.test-rows-from-sheets.html",
        "https://local.test/rows-from-sheets",
    );
    contains_all(
        &written,
        &[
            "Helpful Report",
            "Rated 4.5 stars",
            "Ships from Warehouse\\\nSold by Big Store",
            "[Home](https://local.test/home) [Toys](https://local.test/toys)",
            "Stacked top\n\nStacked bottom",
            "Clamped top\n\nClamped bottom",
            "Track top\n\nTrack bottom",
            "## Card heading\n\nCard words",
            "keeps its line.\n\nBeside it",
            "No sheet top\n\nNo sheet bottom",
            "1. First step\n2. Second step",
            "Full float one\n\nFull float two",
            "Float left\n\nFloat cleared",
            "![Pic](https://local.test/pic.png) Caption beside",
            "Email\n\nWe never share it",
            "Header across\n\nLeft cell\n\nRight cell",
            "Column A1\n\nColumn A2\n\nColumn B1",
            "Later top\n\nLater bottom",
            "Mug $10\n\nCup $12",
            "needs\n\nChange Fee waived on every fare\n\nBaggage",
        ],
    );
    lacks_all(
        &written,
        &[
            "Ships fromWarehouse",
            "Rated\n",
            "oneFull",
            "leftFloat",
            "Pic](https://local.test/pic.png)Caption",
            "Left cell Right",
            "A1 A2",
            "top Later",
            "$10 Cup",
        ],
    );
}

/// A list the style lays out side by side is written as one line, items separated like controls or
/// by the page's drawn separators.
#[test]
fn a_list_drawn_in_a_row_is_written_as_its_line() {
    let written = fixture(
        "local.test-rows-from-sheets.html",
        "https://local.test/rows-from-sheets",
    );
    contains_all(
        &written,
        &[
            "Machine learning · Data science",
            "Ships from US · Star Seller",
            "[Men](https://local.test/men) › [Shoes](https://local.test/shoes)",
        ],
    );
    lacks_all(&written, &["- Machine", "› ·"]);
}

/// A right float before a left one is drawn after it, up to what clears them.
#[test]
fn floated_columns_are_read_in_the_order_they_are_drawn() {
    let written = fixture(
        "local.test-floated-columns.html",
        "https://local.test/floated-columns",
    );
    contains_all(
        &written,
        &[
            "Left column drawn first.\n\nMiddle column drawn second.\n\nRight column drawn last.\n\nBelow the row.",
            "Right box before the words. Words standing between the floats. Left box after the words.",
            "Infobox beside the article.\n\nArticle paragraph flowing around it.",
            "RTL first in source. RTL second in source.",
        ],
    );
    let written = fixture(
        "local.test-buy-box-floated-right.html",
        "https://shop.local.test/notebook-13/p/1",
    );
    contains_all(
        &written,
        &[
            "# Example Notebook 13-inch Laptop with X5 chip",
            "In Stock\n\nAdd to cart\n\n## Product description",
        ],
    );
    lacks_all(&written, &["Add to cart\n\n![Example Notebook"]);
}

/// A box drawn within its line whose content is one line holds its blocks in that line.
#[test]
fn a_box_in_its_line_holds_its_one_line_of_blocks_in_it() {
    assert_eq!(
        markdown(
            "<div>Status <span style=\"display: inline-block\"><div>New</div></span> today</div>"
        ),
        "Status New today"
    );
    assert_eq!(
        markdown(
            "<div>Status <span style=\"display: inline-block; position: absolute\">\
             <div>New</div></span> today</div>"
        ),
        "Status\n\nNew\n\ntoday"
    );
}

/// Shorthands set the longhands a row is read by.
#[test]
fn shorthands_set_the_rows_they_lay_out() {
    assert_eq!(
        markdown(
            "<div style=\"display: flex; flex-flow: column wrap\"><div>Top</div><div>Bottom</div></div>"
        ),
        "Top\n\nBottom"
    );
    assert_eq!(
        markdown(
            "<div style=\"display: grid; grid-template: auto / repeat(2, 1fr)\">\
             <span>Sold by</span><span>Store</span><span>Ships from</span><span>Warehouse</span></div>"
        ),
        "Sold by Store\\\nShips from Warehouse"
    );
}
