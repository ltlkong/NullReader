//! Lists: bulleted and numbered from their `start`, nested, their items as Markdown can write them,
//! and items that show their own numbers not numbered twice.

use crate::support::{events, markdown};

#[test]
fn a_bulleted_list_is_an_item_a_line() {
    assert_eq!(
        markdown("<ul><li>One</li><li>Two</li></ul>"),
        "- One\n- Two"
    );
}

#[test]
fn a_numbered_list_starts_at_its_start() {
    assert_eq!(
        markdown("<ol><li>One</li><li>Two</li></ol>"),
        "1. One\n2. Two"
    );
    assert_eq!(
        markdown("<ol start=\"7\"><li>Seven</li><li>Eight</li></ol>"),
        "7. Seven\n8. Eight"
    );
}

#[test]
fn a_start_is_read_as_html_reads_an_integer() {
    assert_eq!(markdown("<ol start=\" 3rd\"><li>a</li></ol>"), "3. a");
    assert_eq!(markdown("<ol start=\"-2\"><li>a</li></ol>"), "0. a");
    assert_eq!(markdown("<ol start=\"many\"><li>a</li></ol>"), "1. a");
    assert_eq!(
        markdown("<ol start=\"12345678901\"><li>a</li><li>b</li></ol>"),
        "999999998. a\n999999999. b"
    );
}

#[test]
fn nested_lists_are_indented_under_their_item() {
    let html = "<ul><li>Fruit<ul><li>Apple</li><li>Pear</li></ul></li><li>Bread<ol><li>Rye</li></ol></li></ul>";
    let written = markdown(html);
    assert_eq!(written, "- Fruit\n  - Apple\n  - Pear\n- Bread\n  1. Rye");
    assert_eq!(
        events(&written),
        [
            "<list None>",
            "<li>",
            "text:Fruit",
            "<list None>",
            "<li>",
            "text:Apple",
            "</li>",
            "<li>",
            "text:Pear",
            "</li>",
            "</list>",
            "</li>",
            "<li>",
            "text:Bread",
            "<list Some(1)>",
            "<li>",
            "text:Rye",
            "</li>",
            "</list>",
            "</li>",
            "</list>",
        ]
    );
}

#[test]
fn a_nested_list_that_cannot_interrupt_words_follows_a_blank_line() {
    let written = markdown("<ul><li>Steps<ol start=\"3\"><li>Third</li></ol></li></ul>");
    assert_eq!(written, "- Steps\n\n  3. Third");
    assert!(events(&written).contains(&"<list Some(3)>".to_string()));
}

#[test]
fn an_item_of_several_blocks_keeps_them_in_it() {
    let written = markdown("<ol><li><p>First</p><p>More</p></li><li>Second</li></ol>");
    assert_eq!(written, "1. First\n\n   More\n2. Second");
    let read = events(&written);
    assert_eq!(read.iter().filter(|event| *event == "<li>").count(), 2);
}

#[test]
fn items_that_show_their_own_numbers_are_not_numbered_twice() {
    assert_eq!(
        markdown("<ol><li>1. Wash</li><li>2. Dry</li></ol>"),
        "- 1\\. Wash\n- 2\\. Dry"
    );
    assert_eq!(
        markdown("<ol><li><span>1</span> Apple</li><li><span>2</span> Pear</li></ol>"),
        "- 1 Apple\n- 2 Pear"
    );
    assert_eq!(
        markdown("<ol start=\"4\"><li>4) Four</li><li>5) Five</li></ol>"),
        "- 4\\) Four\n- 5\\) Five"
    );
}

#[test]
fn items_whose_numbers_are_not_the_list_numbers_stay_numbered() {
    assert_eq!(
        markdown("<ol><li>1. A</li><li>3. B</li></ol>"),
        "1. 1\\. A\n2. 3\\. B"
    );
    assert_eq!(
        markdown("<ol><li>1 kg of flour</li></ol>"),
        "1. 1 kg of flour"
    );
    assert_eq!(
        markdown("<ol><li>10 apples</li><li>2 pears</li></ol>"),
        "1. 10 apples\n2. 2 pears"
    );
}

#[test]
fn what_a_list_holds_outside_its_items_is_an_item() {
    assert_eq!(
        markdown("<ul>Loose words<li>Item</li><div><li>Wrapped</li></div><p>Block</p></ul>"),
        "- Loose words\n- Item\n- Wrapped\n- Block"
    );
}

#[test]
fn an_item_that_shows_no_words_is_none() {
    assert_eq!(
        markdown(
            "<ul><li></li><li> </li><li>Kept</li><li><img src=\"/x.png\" width=\"10\"></li></ul>"
        ),
        "- Kept"
    );
}

#[test]
fn an_item_that_holds_only_lists_of_its_kind_gives_their_items() {
    assert_eq!(
        markdown("<ul><li><ul><li>A</li><li>B</li></ul></li><li>C</li></ul>"),
        "- A\n- B\n- C"
    );
    assert_eq!(
        markdown("<ul><li><div><ul><li>A</li></ul></div></li></ul>"),
        "- A"
    );
}

#[test]
fn an_item_in_no_list_is_its_content() {
    assert_eq!(
        markdown("<li>Alone</li><li><ul><li>Inner</li></ul></li>"),
        "Alone\n\n- Inner"
    );
}

#[test]
fn lists_that_follow_each_other_stay_apart() {
    let written =
        markdown("<ul><li>A</li></ul><ul><li>B</li></ul><ol><li>C</li></ol><ol><li>D</li></ol>");
    assert_eq!(written, "- A\n\n* B\n\n1. C\n\n1) D");
    assert_eq!(
        events(&written)
            .iter()
            .filter(|event| event.starts_with("<list"))
            .count(),
        4
    );
}

#[test]
fn a_list_item_line_that_looks_like_syntax_is_escaped() {
    let written = markdown("<ul><li>- dash</li><li># hash</li><li>&gt; quote</li></ul>");
    assert_eq!(written, "- \\- dash\n- \\# hash\n- \\> quote");
    assert_eq!(
        events(&written)
            .iter()
            .filter(|event| event.starts_with("text:"))
            .count(),
        3
    );
}

/// A definition list's term is a line in bold, its details under it.
#[test]
fn a_definition_lists_term_is_a_bold_line() {
    assert_eq!(
        markdown(
            "<dl><dt>Annual premium</dt><dd>20%</dd>\
             <dt><a href=\"https://example.com/p\">Plan</a></dt><dd>Gold</dd></dl>"
        ),
        "**Annual premium**\n\n20%\n\n**[Plan](https://example.com/p)**\n\nGold"
    );
    assert_eq!(
        markdown("<dl><dt><p>Size</p><p>in metres</p></dt><dd>3</dd></dl>"),
        "Size\n\nin metres\n\n3"
    );
}
