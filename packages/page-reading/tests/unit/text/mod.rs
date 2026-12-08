use super::*;

#[test]
fn collapses_and_bounds() {
    assert_eq!(collapsed(["  a \n\t b\u{00A0} c\u{200B}d  "]), "a b cd");
    assert_eq!(collapsed(["a ", " b", ""]), "a b");
    assert_eq!(collapsed_bounded(["abc", "def"], 3), "abc\u{2026}");
    assert_eq!(collapsed_len([" a  b "]), 3);
}

#[test]
fn writes_lines_with_no_blank_one() {
    let mut written = Written::new(usize::MAX, Breaks::Lines);
    written.line_end();
    written.push(" a ");
    written.line_end();
    written.push("  ");
    written.line_end();
    written.push("b c ");
    written.line_end();
    assert_eq!(written.finish(), "a\nb c");
}
