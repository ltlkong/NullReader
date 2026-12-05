//! CommonMark escaping, only where page text would read as syntax.

use std::collections::HashMap;

use super::inline::Mode;
use crate::text::{is_markdown_space, is_punctuation};

/// What a written character is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Class {
    /// The page's words.
    Text,
    /// The page's words inside a link's or an image's brackets.
    LinkText,
    /// An emphasis mark.
    Star,
    /// A code span's backtick.
    Tick,
    /// A link's or an image's opening bracket.
    OpenBracket,
    /// Other syntax: brackets, parentheses, tags, a line break.
    Syntax,
    /// Written as it is: a code span's text, an address.
    Verbatim,
    /// The number an address is listed by, written as it is.
    Label,
}

impl Class {
    fn is_text(self) -> bool {
        matches!(self, Class::Text | Class::LinkText)
    }
}

/// The characters written, a backslash before each that would be read as syntax.
pub(crate) fn escaped(
    chars: &[char],
    classes: &[Class],
    mode: Mode,
    by_reference: bool,
) -> (String, Vec<usize>) {
    let mut escape = escapes(chars, classes, mode, by_reference);
    if mode == Mode::Cell {
        for (at, &c) in chars.iter().enumerate() {
            escape[at] |= c == '|';
        }
    }
    let mut out = String::with_capacity(chars.len() + 8);
    let mut labels = Vec::new();
    for (at, &c) in chars.iter().enumerate() {
        if escape[at] {
            out.push('\\');
        }
        if classes[at] == Class::Label && (at == 0 || classes[at - 1] != Class::Label) {
            labels.push(out.len());
        }
        out.push(c);
    }
    (out, labels)
}

/// Which characters are escaped.
fn escapes(chars: &[char], classes: &[Class], mode: Mode, by_reference: bool) -> Vec<bool> {
    let count = chars.len();
    let mut escape = vec![false; count];
    let char_at = |at: usize| chars.get(at).copied();
    let before = |at: usize| at.checked_sub(1).map(|before| chars[before]);
    let class_at = |at: usize| classes.get(at).copied();
    escape_backticks(chars, classes, &mut escape);
    let mut at = 0;
    while at < count {
        if !classes[at].is_text() {
            at += 1;
            continue;
        }
        match chars[at] {
            '\\' => escape[at] = char_at(at + 1).is_some_and(|next| next.is_ascii_punctuation()),
            mark @ ('*' | '_') => {
                let start = at;
                while at < count && chars[at] == mark && classes[at].is_text() {
                    at += 1;
                }
                let (previous, next) = (before(start), char_at(at));
                let space = |c: Option<char>| c.is_none_or(is_markdown_space);
                let punctuation = |c: Option<char>| c.is_some_and(is_punctuation);
                let left = !space(next)
                    && (!punctuation(next) || space(previous) || punctuation(previous));
                let right = !space(previous)
                    && (!punctuation(previous) || space(next) || punctuation(next));
                let read = if mark == '*' {
                    let touches_mark = start.checked_sub(1).and_then(class_at) == Some(Class::Star)
                        || class_at(at) == Some(Class::Star);
                    touches_mark || left || right
                } else {
                    (left && (!right || punctuation(previous)))
                        || (right && (!left || punctuation(next)))
                };
                if read {
                    escape[start..at].fill(true);
                }
                continue;
            }
            '[' => {
                escape[at] = classes[at] == Class::LinkText
                    || (at == 0
                        && mode != Mode::Heading
                        && mode != Mode::Cell
                        && defines_link(chars, at))
                    || (by_reference && names_label(chars, classes, at));
            }
            ']' => escape[at] = classes[at] == Class::LinkText || char_at(at + 1) == Some('('),
            '!' => escape[at] = class_at(at + 1) == Some(Class::OpenBracket),
            '<' => {
                escape[at] = char_at(at + 1).is_some_and(|next| {
                    next.is_ascii_alphabetic() || matches!(next, '/' | '!' | '?')
                });
            }
            '&' => escape[at] = entity_follows(&chars[at + 1..]),
            _ => {}
        }
        at += 1;
    }
    if mode == Mode::Heading {
        escape_closing_sequence(chars, classes, &mut escape);
    } else if mode != Mode::Cell {
        let mut start = 0;
        let mut first = true;
        while start < count {
            let end = chars[start..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(count, |line| start + line);
            if classes[start].is_text() {
                escape_line_start(&chars[start..end], first, &mut escape[start..end]);
            }
            start = end + 1;
            first = false;
        }
    }
    escape
}

/// Text backticks a later run of the same length would close as a code span, or that touch a code
/// span's own.
fn escape_backticks(chars: &[char], classes: &[Class], escape: &mut [bool]) {
    let mut runs = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if chars[at] != '`' || !matches!(classes[at], Class::Text | Class::LinkText | Class::Tick) {
            at += 1;
            continue;
        }
        let start = at;
        let text = classes[at].is_text();
        while at < chars.len() && chars[at] == '`' && classes[at].is_text() == text {
            at += 1;
        }
        runs.push((start, at - start, text));
    }
    let mut last_of_length: HashMap<usize, usize> = HashMap::new();
    for &(start, length, _) in &runs {
        last_of_length.insert(length, start);
    }
    for &(start, length, text) in &runs {
        if !text {
            continue;
        }
        let end = start + length;
        let touches_span = (start > 0 && classes[start - 1] == Class::Tick)
            || classes.get(end) == Some(&Class::Tick);
        if touches_span || last_of_length[&length] > start {
            escape[start..end].fill(true);
        }
    }
}

/// Whether a line starting with `[` at `at` would be read as a link reference definition.
fn defines_link(chars: &[char], at: usize) -> bool {
    let line = chars[at..].iter().take_while(|&&c| c != '\n');
    let mut previous = ' ';
    for &c in line {
        if previous == ']' && c == ':' {
            return true;
        }
        previous = c;
    }
    false
}

/// Whether a `[` of the page's text at `at` opens a number in brackets (`[1]`, `[ 12 ]`).
fn names_label(chars: &[char], classes: &[Class], at: usize) -> bool {
    let text = |at: usize| classes.get(at) == Some(&Class::Text);
    let mut next = at + 1;
    let skip = |next: &mut usize, wanted: fn(char) -> bool| {
        let start = *next;
        while text(*next) && wanted(chars[*next]) {
            *next += 1;
        }
        *next - start
    };
    skip(&mut next, |c| c == ' ' || c == '\t');
    let digits = skip(&mut next, |c| c.is_ascii_digit());
    skip(&mut next, |c| c == ' ' || c == '\t');
    digits > 0 && text(next) && chars[next] == ']'
}

/// Whether what follows an `&` is an entity or a numeric character reference CommonMark would read.
fn entity_follows(after: &[char]) -> bool {
    let semicolon_after = |at: usize| after.get(at) == Some(&';');
    match after {
        ['#', 'x' | 'X', rest @ ..] => {
            let digits = rest.iter().take_while(|c| c.is_ascii_hexdigit()).count();
            (1..=6).contains(&digits) && semicolon_after(2 + digits)
        }
        ['#', rest @ ..] => {
            let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
            (1..=7).contains(&digits) && semicolon_after(1 + digits)
        }
        [first, rest @ ..] if first.is_ascii_alphabetic() => {
            let more = rest
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric())
                .count();
            (1..=31).contains(&more) && semicolon_after(1 + more)
        }
        _ => false,
    }
}

/// What would start a block at the start of a line of a paragraph.
fn escape_line_start(line: &[char], first: bool, escape: &mut [bool]) {
    let Some(&lead) = line.first() else { return };
    let space_or_end = |at: usize| line.get(at).is_none_or(|&c| c == ' ' || c == '\t');
    let run = line.iter().take_while(|&&c| c == lead).count();
    let rest_blank = line[run..].iter().all(|&c| c == ' ' || c == '\t');
    let thematic = matches!(lead, '*' | '-' | '_')
        && line.iter().filter(|&&c| c == lead).count() >= 3
        && line.iter().all(|&c| c == lead || c == ' ' || c == '\t');
    escape[0] |= match lead {
        '#' => run <= 6 && space_or_end(run),
        '>' => true,
        '-' | '+' | '*' => space_or_end(1) || thematic || (!first && lead == '-' && rest_blank),
        '_' => thematic,
        '=' => !first && rest_blank,
        '`' => run >= 3 && !line[run..].contains(&'`'),
        '~' => run >= 3,
        _ => false,
    };
    if lead.is_ascii_digit() {
        let digits = line.iter().take_while(|c| c.is_ascii_digit()).count();
        let delimited = matches!(line.get(digits), Some('.' | ')')) && space_or_end(digits + 1);
        let one = line[..digits]
            .iter()
            .collect::<String>()
            .trim_start_matches('0')
            == "1";
        if digits <= 9 && delimited && (first || one) {
            escape[digits] = true;
        }
    }
}

/// A heading's last `#`s, which a space or nothing before them would make its closing sequence.
fn escape_closing_sequence(chars: &[char], classes: &[Class], escape: &mut [bool]) {
    let end = chars.len();
    let run = chars
        .iter()
        .rev()
        .zip(classes.iter().rev())
        .take_while(|&(&c, class)| c == '#' && class.is_text())
        .count();
    if run == 0 {
        return;
    }
    let start = end - run;
    if start == 0 || chars[start - 1] == ' ' || chars[start - 1] == '\t' {
        escape[start] = true;
    }
}

/// An address as a link destination.
pub(crate) fn destination(address: &str) -> String {
    let mut depth = 0i64;
    let mut balanced = true;
    for c in address.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                balanced &= depth >= 0;
            }
            _ => {}
        }
    }
    balanced &= depth == 0;
    let chars: Vec<char> = address.chars().collect();
    let mut out = String::with_capacity(address.len());
    for (at, &c) in chars.iter().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '(' | ')' if !balanced => {
                out.push('\\');
                out.push(c);
            }
            '&' if entity_follows(&chars[at + 1..]) => out.push_str("\\&"),
            ' ' => out.push_str("%20"),
            c if c.is_control() => {
                let mut buffer = [0u8; 4];
                for byte in c.encode_utf8(&mut buffer).bytes() {
                    out.push_str(&format!("%{byte:02X}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}
