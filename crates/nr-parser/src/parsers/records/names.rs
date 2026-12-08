//! The names and the text of a record's fields: a field name's slug, and a field value's text,
//! collapsed as the shared reading of a page collapses it ([`page_reading::collapsed_bounded`]),
//! bounded to what one value may hold, and its shortened titles read whole.

use page_reading::{MAX_TEXT_CHARS, collapsed_bounded};

/// A field name from free text (headers, attributes): ASCII-folded slug with `_` separators, of at
/// most `most` characters.
pub(crate) fn slug_name(text: &str, most: usize) -> Option<String> {
    let mut slug = slug::slugify(text).replace('-', "_");
    if slug.len() > most {
        slug.truncate(most);
        slug = slug.trim_end_matches('_').to_string();
    }
    (!slug.is_empty()).then_some(slug)
}

/// `s` collapsed, bounded to [`MAX_TEXT_CHARS`].
pub(crate) fn collapse(s: &str) -> String {
    collapsed_bounded([s], MAX_TEXT_CHARS)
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
#[path = "../../../tests/unit/parsers/records/names.rs"]
mod tests;
