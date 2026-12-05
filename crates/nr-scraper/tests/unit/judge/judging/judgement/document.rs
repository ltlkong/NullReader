use super::*;

fn utf8() -> Sniffed {
    html_encoding::sniff(b"", Some("utf-8"))
}

#[test]
fn one_chunk_is_read_where_it_is_and_several_are_joined_to_the_cap() {
    let one = Bytes::from_static(b"<p>one</p>");
    let document = Document::new(std::slice::from_ref(&one), 100, utf8());
    assert_eq!(document.bytes().as_ptr(), one.as_ptr());
    assert_eq!(document.utf8().as_ptr(), one.as_ptr());
    assert!(matches!(document.text(), Cow::Borrowed(_)));
    assert_eq!(document.len(), 10);
    let chunks = [Bytes::from_static(b"<p>a"), Bytes::from_static(b"b</p>")];
    let document = Document::new(&chunks, 6, utf8());
    assert_eq!(document.bytes(), b"<p>ab<");
    assert_eq!(Document::new(&[], 5, utf8()).bytes(), b"");
}

#[test]
fn a_document_in_another_encoding_is_read_decoded_once() {
    // windows-1251 for Привет.
    let one = Bytes::from_static(b"<p>\xCF\xF0\xE8\xE2\xE5\xF2</p>");
    let sniffed = html_encoding::sniff(&one, Some("windows-1251"));
    let document = Document::new(std::slice::from_ref(&one), 100, sniffed);
    assert_eq!(document.text(), "<p>Привет</p>");
    assert_eq!(document.utf8(), "<p>Привет</p>".as_bytes());
    assert_eq!(
        document.utf8().as_ptr(),
        document.utf8().as_ptr(),
        "decoded once"
    );
}

#[test]
fn a_byte_order_mark_is_no_text() {
    let one = Bytes::from_static(b"\xEF\xBB\xBF<p>caf\xC3\xA9</p>");
    let document = Document::new(
        std::slice::from_ref(&one),
        100,
        html_encoding::sniff(&one, None),
    );
    assert_eq!(document.utf8(), "<p>café</p>".as_bytes());
    assert_eq!(document.text(), "<p>café</p>");
}
