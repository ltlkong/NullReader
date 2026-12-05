//! Field-name slugs.

/// Longest field name produced from page text (headers, attributes).
const MAX_NAME_LEN: usize = 40;

/// A field name from free text: ASCII-folded slug with `_` separators.
pub(crate) fn slug_name(text: &str) -> Option<String> {
    let mut slug = slug::slugify(text).replace('-', "_");
    if slug.len() > MAX_NAME_LEN {
        slug.truncate(MAX_NAME_LEN);
        slug = slug.trim_end_matches('_').to_string();
    }
    (!slug.is_empty()).then_some(slug)
}

#[cfg(test)]
#[path = "../../../../tests/unit/parsers/records/helpers/names.rs"]
mod tests;
