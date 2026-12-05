//! Reading a page: its bytes decoded by the Encoding Standard, what never shows and what its markup
//! hides left out, and each tag laid out by the browser's own sheet.

use crate::support::{markdown, markdown_with};
use html_markdown::{KeepAll, Options};

fn decoded(html: &[u8], charset: Option<&str>) -> String {
    markdown_with(html, charset, &Options::default(), &mut KeepAll)
}

#[test]
fn a_byte_order_mark_wins_over_the_charset_given() {
    let html = b"\xEF\xBB\xBF<meta charset=\"windows-1252\"><p>caf\xC3\xA9</p>";
    assert_eq!(decoded(html, Some("windows-1252")), "café");
}

#[test]
fn the_charset_given_wins_over_the_page_meta() {
    let html = b"<meta charset=\"utf-8\"><p>caf\xE9</p>";
    assert_eq!(decoded(html, Some("windows-1252")), "café");
}

#[test]
fn a_charset_given_that_names_no_encoding_is_passed_over() {
    let html = b"<meta charset=\"windows-1252\"><p>caf\xE9</p>";
    assert_eq!(decoded(html, Some("no-such-encoding")), "café");
}

#[test]
fn the_meta_charset_is_found_by_the_prescan() {
    // Shift_JIS for 日本.
    let html = b"<!-- a comment first --><meta charset='shift_jis'><p>\x93\xFA\x96\x7B</p>";
    assert_eq!(decoded(html, None), "日本");
}

#[test]
fn the_meta_content_type_is_found_by_the_prescan() {
    // windows-1251 for Привет.
    let html = b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=windows-1251\"><p>\xCF\xF0\xE8\xE2\xE5\xF2</p>";
    assert_eq!(decoded(html, None), "Привет");
}

#[test]
fn a_meta_content_without_http_equiv_is_no_charset() {
    let html = b"<meta content=\"text/html; charset=windows-1251\"><p>caf\xC3\xA9</p>";
    assert_eq!(decoded(html, None), "café");
}

#[test]
fn a_meta_naming_utf_16_is_read_as_utf_8() {
    let html = b"<meta charset=\"utf-16\"><p>caf\xC3\xA9</p>";
    assert_eq!(decoded(html, None), "café");
}

#[test]
fn without_any_charset_the_page_is_utf_8() {
    assert_eq!(decoded(b"<p>caf\xC3\xA9 \xFF</p>", None), "café \u{FFFD}");
}

#[test]
fn scripts_styles_templates_and_comments_show_nothing() {
    let html = "<head><title>T</title><style>p{}</style></head><body><script>var a = 1;</script>\
                <template><p>later</p></template><!-- note --><p>Shown</p></body>";
    assert_eq!(markdown(html), "Shown");
}

#[test]
fn noscript_is_read_with_scripting_on() {
    assert_eq!(
        markdown("<noscript><p>Turn on scripts</p></noscript><p>Shown</p>"),
        "Shown"
    );
}

#[test]
fn embedded_content_shows_no_text() {
    let html = "<p>A</p><svg><text>drawn</text></svg><iframe>frame</iframe><canvas>no canvas</canvas><p>B</p>";
    assert_eq!(markdown(html), "A\n\nB");
}

#[test]
fn the_hidden_attribute_hides() {
    assert_eq!(markdown("<p hidden>Gone</p><p>Shown</p>"), "Shown");
}

#[test]
fn hidden_until_found_is_shown() {
    assert_eq!(markdown("<p hidden=\"until-found\">Found</p>"), "Found");
}

#[test]
fn an_own_style_of_display_none_hides() {
    let html = "<p style=\"color: red; display: none\">Gone</p>\
                <p style=\"DISPLAY:NONE !important\">Gone</p>\
                <p>Shown</p>";
    assert_eq!(markdown(html), "Shown");
}

#[test]
fn the_display_that_wins_in_an_own_style_decides() {
    let html = "<p style=\"display: none; display: block\">Later wins</p>\
                <p style=\"display: block !important; display: none\">Important wins</p>\
                <p style=\"display: /* a comment */ none\">Gone</p>\
                <p style=\"display: none inline\">Not none</p>";
    assert_eq!(markdown(html), "Later wins\n\nImportant wins\n\nNot none");
}

#[test]
fn a_dialog_shows_only_when_open() {
    assert_eq!(
        markdown("<dialog><p>Closed</p></dialog><dialog open><p>Open</p></dialog>"),
        "Open"
    );
}

/// A popover is drawn only once a click or a script opens it, and a parsed page has none open.
#[test]
fn a_popover_is_hidden_with_all_it_holds_but_an_open_dialog() {
    let html = "<p>Shown</p>\
                <div popover><p>A tip</p><p>Its second line</p></div>\
                <span popover=\"auto\" aria-hidden=\"true\">Copy path</span>\
                <span popover=\"manual\">Manual tip</span>\
                <span popover=\"hint\">Hint tip</span>\
                <dialog popover><p>Closed</p></dialog>\
                <dialog popover open><p>Open</p></dialog>";
    assert_eq!(markdown(html), "Shown\n\nOpen");
}

#[test]
fn aria_hidden_is_shown() {
    assert_eq!(markdown("<p aria-hidden=\"true\">Drawn</p>"), "Drawn");
}

#[test]
fn blocks_are_paragraphs_and_inline_elements_run_on() {
    let html = "<div>One</div><section>Two <span>and</span><em>three</em></section>";
    assert_eq!(markdown(html), "One\n\nTwo and*three*");
}

#[test]
fn anonymous_blocks_are_paragraphs() {
    assert_eq!(
        markdown("<div>Before<p>Inside</p>After</div>"),
        "Before\n\nInside\n\nAfter"
    );
}

#[test]
fn custom_elements_take_their_place_in_a_line_or_stand_alone() {
    let html = "<p>Hi <user-name>Ann</user-name>, welcome.</p><info-card>First</info-card><info-card>Second</info-card>";
    assert_eq!(markdown(html), "Hi Ann, welcome.\n\nFirst\n\nSecond");
}

#[test]
fn white_space_collapses_as_html_shows_it() {
    assert_eq!(
        markdown("<p>  one\n\t two  \u{a0}three </p>"),
        "one two \u{a0}three"
    );
}

#[test]
fn relative_addresses_resolve_against_the_page_and_its_base() {
    assert_eq!(
        markdown("<a href=\"next.html\">Next</a>"),
        "[Next](https://example.com/dir/next.html)"
    );
    assert_eq!(
        markdown("<base href=\"https://other.example/root/\"><a href=\"next.html\">Next</a>"),
        "[Next](https://other.example/root/next.html)"
    );
}

#[test]
fn links_that_go_nowhere_are_their_words() {
    let html = "<p><a href=\"javascript:void(0)\">One</a> <a href=\"#\">Two</a> <a>Three</a></p>";
    assert_eq!(markdown(html), "One Two Three");
}
