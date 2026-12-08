//! Characters as the reading and the writing tell them apart.

use std::{fmt::Write as _, sync::LazyLock};

use regex::Regex;

/// Literal content embedded in Markdown's inline HTML, including attribute values. Character
/// references keep quotes, emphasis, link punctuation and table pipes literal.
pub(crate) fn html_literal(markup: &mut String, value: &str) {
    for c in value.chars() {
        if c.is_ascii_punctuation() {
            write!(markup, "&#{};", u32::from(c)).expect("writes to a string");
        } else if matches!(c, '\n' | '\r' | '\t' | '\u{c}') {
            markup.push(' ');
        } else {
            markup.push(c);
        }
    }
}

/// White space HTML collapses in a line of text.
pub(crate) fn is_collapsible(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0C' | '\r')
}

/// White space of any kind, the no-break space and the byte order mark among it: what shows no
/// word.
pub(crate) fn is_blank(c: char) -> bool {
    c.is_whitespace() || c == '\u{FEFF}'
}

/// Whether a text shows anything but white space.
pub(crate) fn holds_words(text: &str) -> bool {
    text.chars().any(|c| !is_blank(c))
}

/// Whether a character is of Unicode's private use areas.
pub(crate) fn is_icon(c: char) -> bool {
    matches!(
        c,
        '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{FFFFD}' | '\u{100000}'..='\u{10FFFD}'
    )
}

/// A text without its icon characters (`is_icon`); none where it holds none.
pub(crate) fn without_icons(text: &str) -> Option<String> {
    text.contains(is_icon)
        .then(|| text.chars().filter(|&c| !is_icon(c)).collect())
}

/// A text with every run of white space one space, its ends trimmed.
pub(crate) fn collapsed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if is_blank(c) {
            space = !out.is_empty();
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
        }
    }
    out
}

/// A class of characters, read with a regular expression's Unicode classes.
pub(crate) struct Class(LazyLock<Regex>);

impl Class {
    const fn new(build: fn() -> Regex) -> Self {
        Self(LazyLock::new(build))
    }

    /// Whether the character is of the class.
    pub(crate) fn has(&self, c: char) -> bool {
        let mut buffer = [0u8; 4];
        self.0.is_match(c.encode_utf8(&mut buffer))
    }
}

fn class(pattern: &str) -> Regex {
    Regex::new(&format!("^[{pattern}]$")).expect("a character class")
}

/// Writing that sets no spaces between its words.
pub(crate) static UNSPACED: Class = Class::new(|| {
    class(concat!(
        r"\p{scx=Han}\p{scx=Hiragana}\p{scx=Katakana}\p{scx=Bopomofo}",
        r"\x{FF01}-\x{FF60}\x{FFE0}-\x{FFE6}",
        r"\p{scx=Thai}\p{scx=Lao}\p{scx=Khmer}\p{scx=Myanmar}\p{scx=Tibetan}",
    ))
});

/// A letter or a digit.
pub(crate) static WORD: Class = Class::new(|| class(r"\p{L}\p{N}"));

/// A letter.
pub(crate) static LETTER: Class = Class::new(|| class(r"\p{L}"));

/// An upper-case letter.
pub(crate) static UPPER: Class = Class::new(|| class(r"\p{Lu}"));

/// A currency sign.
pub(crate) static CURRENCY: Class = Class::new(|| class(r"\p{Sc}"));

/// A decimal digit.
pub(crate) static DIGIT: Class = Class::new(|| class(r"\p{Nd}"));

/// What ends a word before another starts anew: a lower-case letter, a digit, a closing mark.
pub(crate) static WORD_ENDING: Class = Class::new(|| class(r#"\p{Ll}\p{Nd}.,;:!?)\]”’"'"#));

/// Punctuation as CommonMark reads it: Unicode's punctuation and symbols.
pub(crate) fn is_punctuation(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_punctuation()
    } else {
        PUNCTUATION.has(c)
    }
}

static PUNCTUATION: Class = Class::new(|| class(r"\p{P}\p{S}"));

/// White space as CommonMark reads it.
pub(crate) fn is_markdown_space(c: char) -> bool {
    if c.is_ascii() {
        matches!(c, ' ' | '\t' | '\n' | '\x0C' | '\r')
    } else {
        SPACE_SEPARATOR.has(c)
    }
}

static SPACE_SEPARATOR: Class = Class::new(|| class(r"\p{Zs}"));

/// Whether a character is a letter or digit of writing set with spaces.
pub(crate) fn is_spaced_letter(c: char) -> bool {
    WORD.has(c) && !UNSPACED.has(c)
}
