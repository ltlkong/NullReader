//! A page read as it streams in.

use crate::{Decoding, PRESCAN_BYTES, decode};

/// What `pieces` of a page whose reply named `charset` are given as, fed one by one, and how many
/// pieces were given before its end.
fn read(pieces: &[&[u8]], charset: Option<&str>) -> (String, usize) {
    let mut decoding = Decoding::new(charset);
    let mut text = Vec::new();
    let mut given = 0;
    for piece in pieces {
        decoding.feed(piece, &mut |utf8| {
            text.extend_from_slice(utf8);
            given += 1;
        });
    }
    let before_end = given;
    decoding.end(&mut |utf8| text.extend_from_slice(utf8));
    (String::from_utf8(text).expect("UTF-8 is given"), before_end)
}

#[test]
fn a_page_without_a_charset_is_held_until_the_prescan_can_read_it() {
    let (text, before_end) = read(&[b"<meta charset=windows-1251>", b"<p>\xCF\xF0"], None);
    assert_eq!(text, "<meta charset=windows-1251><p>Пр");
    assert_eq!(before_end, 0, "a short page is held to its end");
    let long = vec![b' '; PRESCAN_BYTES];
    let mut decoding = Decoding::new(None);
    let mut given = 0;
    decoding.feed(&long, &mut |_| given += 1);
    assert_eq!(given, 1);
    assert_eq!(decoding.sniffed().map(|s| s.name()), Some("UTF-8"));
}

#[test]
fn a_charset_given_is_read_after_three_bytes() {
    let mut decoding = Decoding::new(Some("windows-1252"));
    let mut text = Vec::new();
    decoding.feed(b"ca", &mut |utf8| text.extend_from_slice(utf8));
    assert!(text.is_empty() && decoding.sniffed().is_none());
    decoding.feed(b"f\xE9", &mut |utf8| text.extend_from_slice(utf8));
    assert_eq!(text, "café".as_bytes());
}

#[test]
fn a_character_cut_between_pieces_is_read_whole() {
    // Shift_JIS for 日本, each character cut in two.
    let pieces: [&[u8]; 3] = [b"\x93", b"\xFA\x96", b"\x7B"];
    assert_eq!(read(&pieces, Some("shift_jis")).0, "日本");
    // UTF-8 for é, cut in two.
    let pieces: [&[u8]; 2] = [b"caf\xC3", b"\xA9"];
    assert_eq!(read(&pieces, Some("utf-8")).0, "café");
}

#[test]
fn a_malformed_sequence_of_a_utf_8_page_is_given_as_a_replacement_character() {
    assert_eq!(
        read(&[b"caf\xE9 au lait"], Some("utf-8")).0,
        "caf\u{FFFD} au lait"
    );
    // A sequence cut by the page's end.
    assert_eq!(read(&[b"caf\xC3"], Some("utf-8")).0, "caf\u{FFFD}");
}

#[test]
fn a_byte_order_mark_is_read_past() {
    let pieces: [&[u8]; 2] = [b"\xEF\xBB", b"\xBF<p>"];
    assert_eq!(read(&pieces, Some("windows-1252")).0, "<p>");
    let pieces: [&[u8]; 2] = [b"\xFE\xFF\x00<", b"\x00p\x00>"];
    assert_eq!(read(&pieces, None).0, "<p>");
}

#[test]
fn the_stream_reads_as_the_whole_page_is_read() {
    let mut html = b"<meta charset=\"gbk\"><p>".to_vec();
    // GBK for 中文, many times, past the prescan.
    for _ in 0..600 {
        html.extend_from_slice(b"\xD6\xD0\xCE\xC4");
    }
    let pieces: Vec<&[u8]> = html.chunks(7).collect();
    assert_eq!(read(&pieces, None).0, decode(&html, None));
}

#[test]
fn nothing_is_read_after_the_end() {
    let mut decoding = Decoding::new(Some("utf-8"));
    let mut text = Vec::new();
    decoding.feed(b"<p>", &mut |utf8| text.extend_from_slice(utf8));
    decoding.end(&mut |utf8| text.extend_from_slice(utf8));
    decoding.feed(b"more", &mut |utf8| text.extend_from_slice(utf8));
    decoding.end(&mut |utf8| text.extend_from_slice(utf8));
    assert_eq!(text, b"<p>");
}
