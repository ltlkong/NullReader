//! An icon font's characters mean nothing outside the page's font.

use crate::support::markdown;

/// A calendar icon before an article's date.
#[test]
fn an_icon_before_words_is_not_written() {
    assert_eq!(
        markdown("<p><i class=\"icon-font\">&#59394;</i>Nov 23, 2026</p>"),
        "Nov 23, 2026"
    );
}

#[test]
fn icon_characters_among_words_are_left_out_of_them() {
    assert_eq!(
        markdown("<p>Up to50&#xe017; Up to 50% off &#xF0001;now</p>"),
        "Up to50 Up to 50% off now"
    );
}

#[test]
fn an_icon_is_nothing_between_the_things_beside_it() {
    assert_eq!(
        markdown(
            "<div><button>Save</button> <button>&#xe14d;</button> <button>Share</button></div>"
        ),
        "Save · Share"
    );
    assert_eq!(
        markdown("<p><a href=\"/t\">&#xf099;</a> <a href=\"/f\">Follow us</a></p>"),
        "[Follow us](https://example.com/f)"
    );
}

#[test]
fn code_holds_no_icon_characters() {
    let written = markdown("<pre><button>&#xe14d; Copy</button>ls &#xe0b0; -l</pre>");
    assert!(!written.contains(['\u{e14d}', '\u{e0b0}']), "{written}");
    assert!(written.starts_with("Copy\n\n```"), "{written}");
}

#[test]
fn decorative_navigation_glyphs_do_not_become_markdown_lines() {
    assert_eq!(
        markdown(
            "<nav><ol><li>Home</li><li aria-hidden=true role=presentation><span>›</span></li>\
                  <li>Products</li><li aria-hidden=true><span>&gt;</span></li><li>Tools</li>\
                  <li aria-hidden=true>···</li><li aria-hidden=true role=none>★</li></ol></nav>"
        ),
        "1. Home\n2. Products\n3. Tools"
    );
    let written = markdown(
        "<div aria-hidden=true>Visible text &gt; 3</div><p>&gt;</p>\
         <blockquote><p>First</p><p>Second</p></blockquote>\
         <pre><code>&gt;\n</code></pre><p>From $4,800<span aria-hidden=true>+</span></p>\
         <p><span aria-hidden=true>–</span></p>",
    );
    assert!(written.contains("Visible text > 3\n\n\\>"), "{written}");
    assert!(written.contains("> First\n>\n> Second"), "{written}");
    assert!(written.contains("```\n>\n```"), "{written}");
    assert!(written.contains("From $4,800+\n\n–"), "{written}");
}
