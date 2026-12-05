//! Text as a reader is given it: character references decoded, white space squeezed, and bounded.

use std::borrow::Cow;

/// Text content with its character references decoded, as the HTML standard reads them in text.
pub(super) fn decode(text: &str) -> Cow<'_, str> {
    htmlize::unescape(text)
}

/// An attribute value decoded as the standard reads attributes: a legacy
/// name without its `;` followed by a letter, digit or `=` stays as
/// written (`?a=1&copy=2` is an address, not a copyright sign).
pub(super) fn decode_attribute(value: &str) -> Cow<'_, str> {
    htmlize::unescape_attribute(value)
}

/// The text that markup written as text holds: its tags and comments taken out, a space where each
/// was.
pub(super) fn text_of_markup(markup: &str) -> String {
    let mut text = String::with_capacity(markup.len());
    let mut rest = markup;
    while let Some(at) = rest.find('<') {
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        let tag = rest.as_bytes();
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|end| end + 3)
        } else if tag
            .get(1)
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/')
        {
            let mut quote = None;
            tag.iter()
                .position(|b| match (quote, *b) {
                    (None, b'>') => true,
                    (None, b'"' | b'\'') => {
                        quote = Some(*b);
                        false
                    }
                    (Some(open), b) if b == open => {
                        quote = None;
                        false
                    }
                    _ => false,
                })
                .map(|end| end + 1)
        } else {
            // A `<` that opens no tag is text.
            text.push('<');
            rest = &rest[1..];
            continue;
        };
        text.push(' ');
        // Markup cut short: what is left is a tag's.
        rest = end.map_or("", |end| &rest[end..]);
    }
    text.push_str(rest);
    text
}

/// Every run of white space one space, trimmed, cut to `max` characters.
pub(super) fn squeeze(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max * 4));
    let mut chars = 0;
    for word in text.split_whitespace() {
        if chars > 0 {
            if chars == max {
                break;
            }
            out.push(' ');
            chars += 1;
        }
        for ch in word.chars() {
            if chars == max {
                return out;
            }
            out.push(ch);
            chars += 1;
        }
    }
    out
}

/// `text` cut to `max` characters.
pub(super) fn bounded(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => text[..at].to_string(),
        None => text.to_string(),
    }
}

/// Appends to `buf` while it holds fewer than `max` bytes, at a character boundary.
pub(super) fn push_bounded(buf: &mut String, text: &str, max: usize) {
    let room = max.saturating_sub(buf.len());
    if room == 0 {
        return;
    }
    if text.len() <= room {
        buf.push_str(text);
    } else {
        let mut end = room;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        buf.push_str(&text[..end]);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/inspect/text.rs"]
mod tests;
