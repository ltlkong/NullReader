//! The few YAML forms the glance uses: `key: value` lines whose values are
//! strings, counts or block sequences of strings.
//!
//! Strings are plain when every YAML 1.1/1.2 reader would read them back
//! unchanged, else double-quoted. Plain strings never start with an
//! indicator, digit, `+` or `.`, never start or end with whitespace, never
//! contain `: ` or ` #` or end with `:`, contain no non-printable or
//! line-breaking characters, and are not YAML 1.1 booleans/nulls (`yes`,
//! `no`, `on`, `off`, `y`, `n`, `true`, `false`, `null`, `~`), `<<` or `=`.
//! Quoted strings escape `\`, `"`, `\t`, `\n`, `\r`, and other such
//! characters as `\uXXXX`.

use std::fmt::Write;

/// `key: value`, a string.
pub(crate) fn string(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(": ");
    scalar(out, value);
    out.push('\n');
}

/// `key: count`.
pub(crate) fn count(out: &mut String, key: &str, count: usize) {
    writeln!(out, "{key}: {count}").expect("a line written");
}

/// `key:` and the strings, one `  - value` line each.
pub(crate) fn strings(out: &mut String, key: &str, values: &[&str]) {
    out.push_str(key);
    out.push_str(":\n");
    for value in values {
        out.push_str("  - ");
        scalar(out, value);
        out.push('\n');
    }
}

/// A string as a scalar: plain, or double-quoted.
fn scalar(out: &mut String, value: &str) {
    if is_plain(value) {
        out.push_str(value);
        return;
    }
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if !is_printable(c) => write!(out, "\\u{:04X}", u32::from(c)).expect("written"),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The characters a plain scalar never starts with.
const NEVER_FIRST: &str = "-?:,[]{}#&*!|>'\"%@`+.";

/// The words YAML 1.1 reads as a boolean, a null, a merge or a value key.
const READ_OTHERWISE: &[&str] = &[
    "yes", "no", "on", "off", "y", "n", "true", "false", "null", "~", "<<", "=",
];

/// Whether a string is written plain.
fn is_plain(value: &str) -> bool {
    let (Some(first), Some(last)) = (value.chars().next(), value.chars().next_back()) else {
        return false;
    };
    !NEVER_FIRST.contains(first)
        && !first.is_ascii_digit()
        && !first.is_whitespace()
        && !last.is_whitespace()
        && last != ':'
        && !value.contains(": ")
        && !value.contains(" #")
        && value.chars().all(is_printable)
        && !READ_OTHERWISE
            .iter()
            .any(|word| value.eq_ignore_ascii_case(word))
}

/// Whether a character may stand in a scalar as it is.
fn is_printable(c: char) -> bool {
    !c.is_control()
        && !matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{FEFF}' | '\u{FFFE}' | '\u{FFFF}'
        )
}
