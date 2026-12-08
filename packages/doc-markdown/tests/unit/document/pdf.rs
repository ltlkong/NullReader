//! A PDF's Markdown, as `pdf-inspector` writes it, read back into the tree and written by the one
//! writer.

use url::Url;

use super::tree;
use crate::caller::Stop;
use crate::{Writing, write};

/// The Markdown `markdown` reads back as, written by the one writer.
fn written(markdown: &str) -> String {
    let url = Url::parse("https://example.com/docs/teas.pdf").expect("an address");
    let stop = Stop::new(None);
    let tree = tree(markdown, Some(&url), &stop).expect("a reading that runs to its end");
    write::whole(&tree, Some(&url), &Writing::default(), &stop)
        .expect("a writing that runs to its end")
}

#[test]
fn its_raised_and_lowered_runs_are_kept_and_its_underlined_and_struck_runs_are_their_words() {
    assert_eq!(
        written(
            "Yan<sup>1,2</sup> and H<sub>2</sub>O, <u>underlined</u> and <s>struck</s>, **bold<sup>3</sup>**\n"
        ),
        "Yan<sup>1,2</sup> and H<sub>2</sub>O, underlined and struck, **bold<sup>3</sup>**"
    );
}

#[test]
fn inline_html_that_is_none_of_its_tags_is_the_pdfs_own_text() {
    assert_eq!(written("a <sum> b\n"), "a \\<sum> b");
    assert_eq!(
        written("<div>a</div>\n\nText\n"),
        "\\<div>a\\</div>\n\nText"
    );
}

#[test]
fn a_page_mark_shows_nothing() {
    assert_eq!(
        written("<!-- Page 1 -->\n\nFirst page.\n\n<!-- Page 2 -->\n\nSecond page.\n"),
        "First page.\n\nSecond page."
    );
}

#[test]
fn its_blocks_are_read_as_written() {
    assert_eq!(
        written("## Steps\n\n3. Boil\n4. Pour\n\n```\nlet tea = 1;\n```\n\n> Quoted\n"),
        "## Steps\n\n3. Boil\n4. Pour\n\n```\nlet tea = 1;\n```\n\n> Quoted"
    );
}

#[test]
fn a_table_row_short_of_cells_is_filled_empty() {
    assert_eq!(
        written("|a|b|\n|---|---|\n|1|\n"),
        "| a | b |\n| --- | --- |\n| 1 | |"
    );
}

#[test]
fn a_link_is_resolved_against_the_address_and_an_image_is_its_words() {
    assert_eq!(
        written("See [notes](notes.html) and ![Image: Im0](image).\n"),
        "See [notes](https://example.com/docs/notes.html) and Image: Im0."
    );
}
