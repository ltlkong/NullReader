//! Code: a `<pre>` fenced with the language its markup names, its controls moved out, each block in
//! it ending its line.

use crate::support::{events, markdown};

#[test]
fn a_pre_is_fenced_code() {
    let written = markdown("<pre>fn main() {\n    run();\n}\n</pre>");
    assert_eq!(written, "```\nfn main() {\n    run();\n}\n```");
    assert_eq!(
        events(&written),
        [
            "<code Fenced(Borrowed(\"\"))>",
            "text:fn main() {\n    run();\n}\n",
            "</code>"
        ]
    );
}

#[test]
fn the_language_is_read_from_the_pre() {
    assert_eq!(
        markdown("<pre lang=\"Python\">x = 1</pre>"),
        "```python\nx = 1\n```"
    );
    assert_eq!(
        markdown("<pre class=\"brush: ruby\">puts 1</pre>"),
        "```ruby\nputs 1\n```"
    );
}

#[test]
fn the_language_is_read_from_the_code_in_the_pre() {
    assert_eq!(
        markdown("<pre><code class=\"hljs language-rust\">let a = 1;</code></pre>"),
        "```rust\nlet a = 1;\n```"
    );
}

#[test]
fn the_language_is_read_from_a_wrapper_up_to_two_levels() {
    assert_eq!(
        markdown("<div class=\"highlight highlight-source-python\"><pre>print(1)</pre></div>"),
        "```python\nprint(1)\n```"
    );
    assert_eq!(
        markdown("<div class=\"language-js\"><div><pre>let a;</pre></div></div>"),
        "```js\nlet a;\n```"
    );
    assert_eq!(
        markdown("<div class=\"language-js\"><div><div><pre>let a;</pre></div></div></div>"),
        "```\nlet a;\n```"
    );
}

#[test]
fn a_wrapper_lang_names_words_not_code() {
    assert_eq!(
        markdown("<div lang=\"en\"><pre>text</pre></div>"),
        "```\ntext\n```"
    );
}

#[test]
fn the_controls_of_a_code_block_go_before_it() {
    let html = "<div class=\"language-sh\"><pre><button>Copy</button><span role=\"button\">Wrap</span>cargo test</pre></div>";
    assert_eq!(markdown(html), "Copy · Wrap\n\n```sh\ncargo test\n```");
}

#[test]
fn each_block_in_code_ends_its_line() {
    let html = "<pre><code><div class=\"line\">let a = 1;</div><div class=\"line\">let b = 2;</div><span>c</span><br>d</code></pre>";
    assert_eq!(markdown(html), "```\nlet a = 1;\nlet b = 2;\nc\nd\n```");
}

#[test]
fn what_is_hidden_in_code_is_left_out() {
    assert_eq!(
        markdown("<pre>shown<span hidden>hidden</span> too</pre>"),
        "```\nshown too\n```"
    );
}

#[test]
fn a_fence_is_longer_than_any_run_of_backticks_in_the_code() {
    let written = markdown("<pre>```\nnested\n```</pre>");
    assert_eq!(written, "````\n```\nnested\n```\n````");
    assert_eq!(events(&written)[1], "text:```\nnested\n```\n");
}

#[test]
fn lines_of_spaces_in_code_are_empty() {
    assert_eq!(markdown("<pre>a\n   \nb</pre>"), "```\na\n\nb\n```");
}

#[test]
fn code_with_no_words_is_none() {
    assert_eq!(markdown("<p>A</p><pre>  \n </pre><p>B</p>"), "A\n\nB");
}

#[test]
fn code_in_a_list_item_is_indented_with_it() {
    let written = markdown("<ol><li>Run<pre>make\nmake test</pre></li></ol>");
    assert_eq!(written, "1. Run\n\n   ```\n   make\n   make test\n   ```");
    assert!(events(&written).contains(&"text:make\nmake test\n".to_string()));
}

#[test]
fn inline_code_is_marked_and_its_white_space_collapsed() {
    let written = markdown("<p>Run <code> cargo\n  test </code>now</p>");
    assert_eq!(written, "Run `cargo test` now");
    assert_eq!(
        events(&written),
        ["<p>", "text:Run ", "code:cargo test", "text: now", "</p>"]
    );
}

#[test]
fn inline_code_holding_backticks_is_fenced_longer() {
    let written = markdown("<p><code>a`b</code> and <code>`tick</code></p>");
    assert_eq!(written, "``a`b`` and `` `tick ``");
    assert_eq!(
        events(&written),
        ["<p>", "code:a`b", "text: and ", "code:`tick", "</p>"]
    );
}

#[test]
fn marks_in_inline_code_are_its_text() {
    assert_eq!(markdown("<p><code>a <b>*b*</b> c</code></p>"), "`a *b* c`");
}

/// Code holds no image: a key's picture in a shortcut is its words.
#[test]
fn an_image_in_inline_code_is_its_alternative_text() {
    assert_eq!(
        markdown(
            "<p>Copy <code>CTRL + <img src=\"https://example.com/mouse.svg\" alt=\"Left Mouse Button\"></code></p>"
        ),
        "Copy `CTRL + Left Mouse Button`"
    );
}

/// A JSON viewer holds its document raw in a `<pre>` it hides, and draws a tree of it.
#[test]
fn a_documents_raw_code_beside_its_tree_is_written_in_its_place() {
    let viewer = "<div><pre style=\"display: none\">{\"id\": 1, \"name\": \"Coffee\", \"tags\": [\"a\"]}</pre>\
                  <ul><li>{<ul><li>\"id\": 1</li><li>\"name\": \"Coffee\"</li>\
                  <li>\"tags\": [<ul><li>\"a\"</li></ul>]</li></ul>}</li></ul></div>";
    assert_eq!(
        markdown(viewer),
        "```\n{\"id\": 1, \"name\": \"Coffee\", \"tags\": [\"a\"]}\n```"
    );
    // A hidden `<pre>` beside an ordinary list is not written.
    assert_eq!(
        markdown(
            "<div><pre style=\"display: none\">{\"id\": 1}</pre><ul><li>One</li><li>Two</li></ul></div>"
        ),
        "- One\n- Two"
    );
}
