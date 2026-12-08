//! How a page is read: a byte order mark, then the charset its reply named,
//! then its `<meta>`, then UTF-8.

use crate::{charset_named, decode, decode_text, sniff};

#[test]
fn a_byte_order_mark_wins_over_the_charset_given() {
    let html = b"\xEF\xBB\xBF<meta charset=\"windows-1252\"><p>caf\xC3\xA9</p>";
    let sniffed = sniff(html, Some("windows-1252"));
    assert_eq!((sniffed.name(), sniffed.bom()), ("UTF-8", 3));
    assert_eq!(
        decode(html, Some("windows-1252")),
        "<meta charset=\"windows-1252\"><p>café</p>"
    );
}

#[test]
fn a_utf_16_byte_order_mark_reads_the_page_as_utf_16() {
    let html = b"\xFF\xFE<\x00p\x00>\x00\xE9\x00";
    assert_eq!(decode(html, None), "<p>é");
}

#[test]
fn the_charset_given_wins_over_the_page_meta() {
    let html = b"<meta charset=\"utf-8\"><p>caf\xE9</p>";
    assert_eq!(sniff(html, Some("windows-1252")).name(), "windows-1252");
    assert_eq!(
        decode(html, Some("windows-1252")),
        "<meta charset=\"utf-8\"><p>café</p>"
    );
}

#[test]
fn a_charset_given_that_names_no_encoding_is_passed_over() {
    let html = b"<meta charset=\"windows-1252\"><p>caf\xE9</p>";
    assert_eq!(sniff(html, Some("no-such-encoding")).name(), "windows-1252");
}

#[test]
fn the_meta_charset_is_found_by_the_prescan() {
    // Shift_JIS for 日本.
    let html = b"<!-- a comment first --><meta charset='shift_jis'><p>\x93\xFA\x96\x7B</p>";
    assert_eq!(sniff(html, None).name(), "Shift_JIS");
    assert!(decode(html, None).ends_with("<p>日本</p>"));
}

#[test]
fn the_meta_content_type_is_found_by_the_prescan() {
    let html = b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=windows-1251\">";
    assert_eq!(sniff(html, None).name(), "windows-1251");
}

#[test]
fn a_meta_content_without_http_equiv_is_no_charset() {
    let html = b"<meta content=\"text/html; charset=windows-1251\">";
    assert_eq!(sniff(html, None).name(), "UTF-8");
}

#[test]
fn a_meta_naming_utf_16_is_read_as_utf_8() {
    assert_eq!(sniff(b"<meta charset=\"utf-16\">", None).name(), "UTF-8");
}

#[test]
fn a_meta_past_the_prescan_is_not_read() {
    let mut html = b"<p>".to_vec();
    html.extend(std::iter::repeat_n(b'x', 1024));
    html.extend_from_slice(b"<meta charset=\"windows-1251\">");
    assert_eq!(sniff(&html, None).name(), "UTF-8");
}

#[test]
fn without_any_charset_the_page_is_utf_8_and_malformed_bytes_are_replaced() {
    assert_eq!(sniff(b"<p>", None).name(), "UTF-8");
    assert_eq!(
        decode(b"<p>caf\xC3\xA9 \xFF</p>", None),
        "<p>café \u{FFFD}</p>"
    );
}

#[test]
fn a_utf_8_page_is_read_where_it_is() {
    let html = "<p>café</p>".as_bytes();
    assert!(matches!(decode(html, None), std::borrow::Cow::Borrowed(_)));
}

#[test]
fn the_charset_a_content_type_names() {
    assert_eq!(
        charset_named("text/html; charset=UTF-8").as_deref(),
        Some("utf-8")
    );
    assert_eq!(
        charset_named("text/html;charset=\"shift_jis\" ; q=1").as_deref(),
        Some("shift_jis")
    );
    assert_eq!(
        charset_named("text/html; Charset=gbk").as_deref(),
        Some("gbk")
    );
    assert_eq!(charset_named("text/html"), None);
    assert_eq!(charset_named("text/html; charset="), None);
    assert_eq!(charset_named("charset=utf-8"), None);
}

#[test]
fn a_text_file_is_read_by_its_charset_never_by_a_meta_it_holds() {
    // A UTF-8 Markdown file whose code sample names another charset.
    let markdown = "```html\n<meta charset=\"iso-8859-1\">\n```\n\nCafé\n";
    assert_eq!(decode_text(markdown.as_bytes(), None), markdown);
    let json = "{\"snippet\": \"<meta charset='windows-1252'>\", \"name\": \"Café\"}";
    assert_eq!(decode_text(json.as_bytes(), None), json);
}

#[test]
fn a_text_file_is_read_by_its_byte_order_mark_then_its_charset_then_as_utf_8() {
    assert_eq!(
        decode_text(b"\xEF\xBB\xBFcaf\xC3\xA9", Some("windows-1252")),
        "café"
    );
    assert_eq!(decode_text(b"\xCF\xF0\xE8", Some("windows-1251")), "При");
    assert_eq!(decode_text(b"caf\xE9", None), "caf\u{FFFD}");
}
