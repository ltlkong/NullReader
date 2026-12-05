//! Headings as an outline: none empty or nested, each one line of words, one title, no level
//! skipped, none inside a list item, and a link around one put on it.

use crate::support::{events, fixture, markdown};

#[test]
fn a_heading_is_written_at_its_level() {
    let written = markdown("<h1>Title</h1><p>Body</p>");
    assert_eq!(written, "# Title\n\nBody");
    assert_eq!(
        events(&written),
        ["<h1>", "text:Title", "</h1>", "<p>", "text:Body", "</p>"]
    );
}

#[test]
fn a_heading_that_shows_no_words_is_none() {
    assert_eq!(
        markdown(
            "<h2></h2><h2> <img src=\"/i.png\" width=\"12\"> </h2><h2><span> </span></h2><p>Body</p>"
        ),
        "Body"
    );
}

#[test]
fn a_heading_holding_a_heading_is_no_heading() {
    assert_eq!(
        markdown("<h1>Title</h1><h2><div><h3>Inner</h3></div>After</h2>"),
        "# Title\n\n## Inner\n\nAfter"
    );
}

#[test]
fn the_first_title_is_the_only_one() {
    assert_eq!(
        markdown("<h1>Site</h1><h1>Article</h1><h2>Part</h2><h1>Comments</h1>"),
        "# Site\n\n## Article\n\n### Part\n\n## Comments"
    );
}

#[test]
fn no_level_is_skipped() {
    assert_eq!(
        markdown("<h1>T</h1><h3>A</h3><h5>B</h5><h3>C</h3><h6>D</h6>"),
        "# T\n\n## A\n\n### B\n\n## C\n\n### D"
    );
}

#[test]
fn a_page_without_a_title_keeps_its_first_level() {
    assert_eq!(
        markdown("<h3>A</h3><h4>B</h4><h6>C</h6>"),
        "### A\n\n#### B\n\n##### C"
    );
}

#[test]
fn a_heading_in_a_list_item_with_more_is_a_bold_line() {
    let written = markdown("<ul><li><h3>Card</h3><p>Its text</p></li></ul>");
    assert_eq!(written, "- **Card**\n\n  Its text");
}

#[test]
fn a_heading_that_is_all_its_item_shows_is_its_words() {
    assert_eq!(
        markdown("<ul><li><h3><a href=\"/a\">First</a></h3></li><li><h3>Second</h3></li></ul>"),
        "- [First](https://example.com/a)\n- Second"
    );
}

#[test]
fn a_link_around_a_heading_is_put_on_the_heading() {
    let written = markdown("<a href=\"/post\"><h2>Post title</h2><p>Summary</p></a>");
    assert_eq!(
        written,
        "## [Post title](https://example.com/post)\n\nSummary"
    );
    assert_eq!(
        events(&written)[..2],
        ["<h2>", "<a https://example.com/post>"]
    );
}

#[test]
fn a_link_around_blocks_is_one_line_of_its_words() {
    assert_eq!(
        markdown("<a href=\"/card\"><div>Card name</div><div>From $10</div></a>"),
        "[Card name From $10](https://example.com/card)"
    );
}

#[test]
fn a_heading_is_one_line() {
    assert_eq!(
        markdown("<h2>One<br>Two <p>three</p></h2>"),
        "## One Two three"
    );
}

#[test]
fn a_heading_keeps_its_marks() {
    let written = markdown("<h2>The <em>best</em> one</h2>");
    assert_eq!(written, "## The *best* one");
    assert_eq!(
        events(&written),
        [
            "<h2>",
            "text:The ",
            "<em>",
            "text:best",
            "</em>",
            "text: one",
            "</h2>"
        ]
    );
}

#[test]
fn a_heading_that_ends_with_hashes_keeps_them() {
    let written = markdown("<h2>Issue ##</h2><h3>C#</h3>");
    assert_eq!(written, "## Issue \\##\n\n### C#");
    assert_eq!(
        events(&written),
        ["<h2>", "text:Issue ##", "</h2>", "<h3>", "text:C#", "</h3>"]
    );
}

/// Blocks that make one heading's worth are one heading line; more is the heading, then each block.
#[test]
fn a_heading_holding_blocks_is_one_line_or_its_first_line_and_a_body() {
    let written = fixture(
        "local.test-headings-outline.html",
        "https://local.test/headings-outline",
    );
    for held in [
        "# Page title\n",
        "## Buy New $200.00",
        "## Part one",
        "### Glued pieces",
        "#### Deep under part one",
        "### Used – Very Good\n\n$159.99\n\nFREE delivery Wednesday\n\nShips from Warehouse",
        "### BILLY Bookcase, white, 63x11x79 1/2 \"",
        "### [Up to 50](https://local.test/deal)",
        "## Second first-level",
        "### Under the second",
        "- **[Post in a list](https://local.test/post)**",
        "  Post body.",
        "- **Bold** post",
    ] {
        assert!(written.contains(held), "{held}: {written}");
    }
    for lacked in ["<br>", "Buy New$", "- #", "****", "#####", "Up to50"] {
        assert!(!written.contains(lacked), "{lacked}: {written}");
    }
}

#[test]
fn a_long_heading_is_its_first_line_and_a_body() {
    let long = "words ".repeat(25);
    assert_eq!(
        markdown(&format!(
            "<h2><div><span>Title</span></div><div>{long}</div></h2>"
        )),
        format!("## Title\n\n{}", long.trim_end())
    );
}

#[test]
fn a_heading_holding_a_list_first_is_its_body_alone() {
    assert_eq!(
        markdown("<h3><ul><li>One</li><li>Two</li></ul></h3><p>After</p>"),
        "- One\n- Two\n\nAfter"
    );
}

#[test]
fn a_link_around_blocks_in_a_heading_stays_a_link() {
    assert_eq!(
        markdown("<h3><a href=\"/p\"><div>Title</div><div>Kind</div></a></h3>"),
        "### [Title Kind](https://example.com/p)"
    );
    assert_eq!(
        markdown("<h3><a href=\"/p\"><div>Title</div></a><div>One</div><div>Two</div></h3>"),
        "### [Title](https://example.com/p)\n\nOne\n\nTwo"
    );
}

#[test]
fn what_an_inline_wrapper_holds_after_its_blocks_runs_on_with_what_follows() {
    assert_eq!(
        markdown("<h3><span><div>Eyebrow</div>Title</span> more</h3>"),
        "### Eyebrow Title more"
    );
    assert_eq!(
        markdown("<h3><div>One</div><div>Two</div>Three</h3>"),
        "### One\n\nTwo\n\nThree"
    );
}
