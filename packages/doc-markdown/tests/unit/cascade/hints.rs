//! The presentational hints read as CSS.

use super::*;

#[test]
fn a_legacy_colour_is_read_as_the_html_standard_reads_one() {
    assert_eq!(legacy_colour("#ff6600").as_deref(), Some("#ff6600"));
    assert_eq!(legacy_colour(" FF6600 ").as_deref(), Some("#ff6600"));
    assert_eq!(legacy_colour("#f60").as_deref(), Some("#ff6600"));
    assert_eq!(legacy_colour("White").as_deref(), Some("white"));
    // Not hex but read all the same, digit by digit.
    assert_eq!(legacy_colour("chucknorris").as_deref(), Some("#c00000"));
    assert_eq!(legacy_colour("#abcd").as_deref(), Some("#abcd00"));
    assert_eq!(legacy_colour("transparent"), None);
    assert_eq!(legacy_colour("  "), None);
}

#[test]
fn a_legacy_font_size_is_one_of_seven_sizes() {
    assert_eq!(legacy_font_px("3"), Some(16));
    assert_eq!(legacy_font_px("+1"), Some(18));
    assert_eq!(legacy_font_px("-2"), Some(10));
    assert_eq!(legacy_font_px("9"), Some(48));
    assert_eq!(legacy_font_px("0"), Some(10));
    assert_eq!(legacy_font_px("big"), None);
    assert_eq!(legacy_font_px(""), None);
}

#[test]
fn a_font_face_is_a_family_list_with_its_generic_families_unquoted() {
    assert_eq!(
        font_families("Verdana, 'Geneva' ,sans-serif"),
        r#""Verdana","Geneva",sans-serif"#
    );
}
