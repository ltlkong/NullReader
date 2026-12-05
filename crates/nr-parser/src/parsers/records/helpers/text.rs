//! Text of a field value: collapsed as the shared reading of a page collapses it
//! ([`page_reading::TextBuf`]), bounded to what one value may hold, and its shortened titles read
//! whole.

use page_reading::{MAX_TEXT_CHARS, TextBuf};

/// `s` with whitespace collapsed and trimmed, bounded to [`MAX_TEXT_CHARS`].
pub(crate) fn collapse(s: &str) -> String {
    let mut buf = TextBuf::new(MAX_TEXT_CHARS);
    buf.push(s);
    buf.finish()
}

/// Letters and digits in `s`: separators like ` | ` or ` by ` carry none or almost none.
pub(crate) fn alnum_count(s: &str) -> usize {
    s.chars().filter(|c| c.is_alphanumeric()).count()
}

/// Sites shorten long titles for display ("A Light in the...") and keep the full text in a `title`
/// attribute.
pub(crate) fn expand_ellipsis(text: &str, full: Option<&str>) -> Option<String> {
    let stem = text
        .strip_suffix("...")
        .or_else(|| text.strip_suffix('\u{2026}'))?
        .trim_end();
    let full = collapse(full?);
    (full.len() > stem.len() && full.starts_with(stem)).then_some(full)
}

#[cfg(test)]
#[path = "../../../../tests/unit/parsers/records/helpers/text.rs"]
mod tests;
