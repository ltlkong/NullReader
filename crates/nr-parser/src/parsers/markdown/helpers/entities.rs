use std::borrow::Cow;

/// Longest character reference name in the HTML standard, without the `&` and the `;`.
const LONGEST_NAME: usize = 31;

/// Decode HTML character references in text content.
pub(crate) fn decode(input: &str) -> Cow<'_, str> {
    htmlize::unescape(input)
}

/// Length of a trailing fragment that may be the start of an entity cut off by a chunk boundary
/// (`...&am` | `p;...`).
pub(crate) fn incomplete_tail(input: &str) -> usize {
    match input.rfind('&') {
        Some(amp) => {
            let tail = &input[amp + 1..];
            // A numeric reference (`#x` and hex digits) is shorter than the longest name in
            // practice.
            let plausible = tail.len() <= LONGEST_NAME
                && tail.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'#');
            if plausible { input.len() - amp } else { 0 }
        }
        None => 0,
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/parsers/markdown/helpers/entities.rs"]
mod tests;
