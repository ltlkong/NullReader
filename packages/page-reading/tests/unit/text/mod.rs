use super::*;

#[test]
fn collapses_and_bounds() {
    let mut buf = TextBuf::new(MAX_TEXT_CHARS);
    buf.push("  a \n\t b\u{00A0} c\u{200B}d  ");
    assert_eq!(buf.finish(), "a b cd");
    let mut buf = TextBuf::new(3);
    buf.push("abcdef");
    assert!(buf.is_full());
    assert_eq!(buf.finish(), "abc\u{2026}");
}
