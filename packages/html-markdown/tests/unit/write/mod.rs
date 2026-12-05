//! Writing: CommonMark escaped only where the page's text would be read as syntax, no runs of blank
//! lines and no lines of spaces outside code, and what is written read back by a CommonMark parser
//! as it was meant.

use crate::support::{events, markdown, read_text};

/// Text that CommonMark reads back as the same text, and the Markdown it was written as.
fn written_as(html: &str, markdown_expected: &str, text: &str) {
    let written = markdown(html);
    assert_eq!(written, markdown_expected, "written for {html:?}");
    assert_eq!(
        read_text(&written),
        format!("{text}\n"),
        "read back from {written:?}"
    );
}

#[test]
fn text_that_is_no_syntax_is_not_escaped() {
    written_as(
        "<p>snake_case, 2 * 3, a_b_c, file.rs (see [1]) #tag 1.5 ~ = + - &lt;3</p>",
        "snake_case, 2 * 3, a_b_c, file.rs (see [1]) #tag 1.5 ~ = + - <3",
        "snake_case, 2 * 3, a_b_c, file.rs (see [1]) #tag 1.5 ~ = + - <3",
    );
}

#[test]
fn emphasis_marks_in_text_are_escaped() {
    written_as(
        "<p>2*3*4 and _under_ and **not bold**</p>",
        "2\\*3\\*4 and \\_under\\_ and \\*\\*not bold\\*\\*",
        "2*3*4 and _under_ and **not bold**",
    );
}

#[test]
fn backticks_in_text_are_escaped_where_they_would_be_code() {
    written_as(
        "<p>`quoted` and a lone ` tick</p>",
        "\\`quoted\\` and a lone ` tick",
        "`quoted` and a lone ` tick",
    );
}

#[test]
fn brackets_in_text_are_escaped_where_they_would_be_a_link() {
    written_as(
        "<p>[a](b) and ![c](d)</p>",
        "[a\\](b) and ![c\\](d)",
        "[a](b) and ![c](d)",
    );
    written_as(
        "<p>[ref]: /target</p>",
        "\\[ref]: /target",
        "[ref]: /target",
    );
}

#[test]
fn brackets_in_link_words_are_escaped() {
    let written = markdown("<p><a href=\"/x\">[1] note]</a></p>");
    assert_eq!(written, "[\\[1\\] note\\]](https://example.com/x)");
    assert_eq!(
        events(&written)[1..4],
        ["<a https://example.com/x>", "text:[1] note]", "</a>"]
    );
}

#[test]
fn html_and_entities_in_text_are_escaped() {
    written_as(
        "<p>&lt;div&gt; &lt;/p&gt; &lt;!-- --&gt; &amp;copy; &amp;#169; a&lt;b</p>",
        "\\<div> \\</p> \\<!-- --> \\&copy; \\&#169; a\\<b",
        "<div> </p> <!-- --> &copy; &#169; a<b",
    );
}

#[test]
fn backslashes_are_escaped_before_punctuation() {
    written_as(
        "<p>C:\\dir\\file and \\*</p>",
        "C:\\dir\\file and \\\\\\*",
        "C:\\dir\\file and \\*",
    );
}

#[test]
fn line_starts_that_would_be_blocks_are_escaped() {
    written_as(
        "<p># Not a heading</p>",
        "\\# Not a heading",
        "# Not a heading",
    );
    written_as("<p>- not an item</p>", "\\- not an item", "- not an item");
    written_as("<p>+ not an item</p>", "\\+ not an item", "+ not an item");
    written_as("<p>* not an item</p>", "\\* not an item", "* not an item");
    written_as(
        "<p>1. not an item</p>",
        "1\\. not an item",
        "1. not an item",
    );
    written_as(
        "<p>3) not an item</p>",
        "3\\) not an item",
        "3) not an item",
    );
    written_as(
        "<p>&gt; not a quote</p>",
        "\\> not a quote",
        "> not a quote",
    );
    written_as("<p>***</p>", "\\***", "***");
    written_as("<p>___</p>", "\\___", "___");
    written_as("<p>```js</p>", "\\```js", "```js");
    written_as("<p>~~~</p>", "\\~~~", "~~~");
}

#[test]
fn line_starts_after_a_line_break_are_escaped() {
    written_as("<p>Title<br>===</p>", "Title\\\n\\===", "Title\n===");
    written_as("<p>Title<br>---</p>", "Title\\\n\\---", "Title\n---");
    written_as(
        "<p>Step<br>1. first<br>2. second</p>",
        "Step\\\n1\\. first\\\n2. second",
        "Step\n1. first\n2. second",
    );
    written_as("<p>Item<br>- one</p>", "Item\\\n\\- one", "Item\n- one");
}

#[test]
fn no_space_is_made_in_text_written_without_spaces() {
    written_as(
        "<p>请点击<a href=\"/x\">这里</a>查看<b>详情</b>。</p>",
        "请点击[这里](https://example.com/x)查看**详情**。",
        "请点击这里查看详情。",
    );
}

#[test]
fn no_runs_of_blank_lines_and_no_lines_of_spaces_outside_code() {
    let html = "<div>\n\n<p>A</p>\n\n\n<div> <div>\u{a0}</div> </div><p> </p><br><br>\
                <blockquote><p>B</p><p> </p><p>C</p></blockquote>\
                <ul><li>D<p> </p><p>E</p></li></ul><pre>F\n\n\n\nG</pre><p>H  </p></div>";
    let written = markdown(html);
    assert_eq!(
        written,
        "A\n\n> B\n>\n> C\n\n- D\n\n  E\n\n```\nF\n\n\n\nG\n```\n\nH"
    );
    // Outside code, whose lines are the page's own.
    let mut in_code = false;
    let mut blank_before = false;
    for line in written.lines() {
        if line.starts_with("```") || in_code {
            in_code ^= line.starts_with("```");
            blank_before = false;
            continue;
        }
        assert!(
            line.is_empty() || !line.trim().is_empty(),
            "a line of spaces in {written:?}"
        );
        assert_eq!(
            line,
            line.trim_end_matches([' ', '\t']),
            "spaces at a line's end in {written:?}"
        );
        assert!(
            !(blank_before && line.is_empty()),
            "a run of blank lines in {written:?}"
        );
        blank_before = line.is_empty();
    }
}

#[test]
fn a_no_break_space_alone_shows_as_nothing() {
    assert_eq!(markdown("<p>A</p><p>\u{a0}</p><p>B</p>"), "A\n\nB");
}

#[test]
fn what_is_written_reads_back_as_the_page_structure() {
    let html = "<h1>Guide</h1><p>Read <a href=\"/start\">this</a> first.</p>\
                <h2>Steps</h2><ol><li>Install</li><li>Run <code>tool --go</code></li></ol>\
                <pre class=\"language-sh\">tool --go\n</pre><ul><li>Note</li></ul>";
    let written = markdown(html);
    assert_eq!(
        events(&written),
        [
            "<h1>",
            "text:Guide",
            "</h1>",
            "<p>",
            "text:Read ",
            "<a https://example.com/start>",
            "text:this",
            "</a>",
            "text: first.",
            "</p>",
            "<h2>",
            "text:Steps",
            "</h2>",
            "<list Some(1)>",
            "<li>",
            "text:Install",
            "</li>",
            "<li>",
            "text:Run ",
            "code:tool --go",
            "</li>",
            "</list>",
            "<code Fenced(Borrowed(\"sh\"))>",
            "text:tool --go\n",
            "</code>",
            "<list None>",
            "<li>",
            "text:Note",
            "</li>",
            "</list>",
        ]
    );
}
