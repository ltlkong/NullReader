//! A robots.txt's text as given: whole up to 500 KiB, cut after the last line end within them past
//! it.

use super::*;

#[test]
fn a_text_within_500_kib_is_given_whole() {
    assert_eq!(
        kept(b"User-agent: *\nDisallow: /cart"),
        "User-agent: *\nDisallow: /cart"
    );
    assert_eq!(kept(b""), "");
}

#[test]
fn a_longer_text_is_cut_at_the_last_line_end_within_500_kib() {
    let line = format!("Disallow: /{}\n", "a".repeat(1_000));
    let text = line.repeat(MOST_TEXT_BYTES / line.len() + 2);
    let given = kept(text.as_bytes());
    assert_eq!(given.len(), MOST_TEXT_BYTES / line.len() * line.len());
    assert!(given.ends_with('\n'));
    assert!(text.starts_with(&given));
    // A line end of CR alone ends a line as well.
    let text = line
        .replace('\n', "\r")
        .repeat(MOST_TEXT_BYTES / line.len() + 2);
    assert!(kept(text.as_bytes()).ends_with('\r'));
}

#[test]
fn a_first_line_longer_than_500_kib_leaves_nothing() {
    let text = format!("# {}\nDisallow: /\n", "a".repeat(MOST_TEXT_BYTES));
    assert_eq!(kept(text.as_bytes()), "");
}
