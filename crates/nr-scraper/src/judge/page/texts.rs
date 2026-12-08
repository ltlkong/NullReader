//! The texts of a parsed page and what is counted of them.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::judge::tree::{NodeId, NodeKind, Tree};

/// Elements whose content is raw text no reader sees.
const RAW_TEXT: [&str; 3] = ["script", "style", "noscript"];

pub(super) fn is_raw_text(name: &str) -> bool {
    RAW_TEXT.contains(&name)
}

/// A template the page keeps for later.
pub(super) fn is_kept_template(tree: &dyn Tree, node: NodeId) -> bool {
    tree.name(node) == "template"
        && tree.attr(node, "shadowrootmode").is_none()
        && tree.attr(node, "shadowroot").is_none()
}

/// Nothing under the element is read as the page's: raw text, or a kept template.
pub(super) fn is_unread(tree: &dyn Tree, node: NodeId) -> bool {
    is_raw_text(tree.name(node)) || is_kept_template(tree, node)
}

/// Nodes in document order, each once: a set asked by binary search.
pub(super) fn holds(sorted: &[NodeId], node: NodeId) -> bool {
    sorted.binary_search(&node).is_ok()
}

fn ancestor_in(tree: &dyn Tree, node: NodeId, sorted: &[NodeId]) -> bool {
    let mut up = tree.parent(node);
    while let Some(n) = up {
        if holds(sorted, n) {
            return true;
        }
        up = tree.parent(n);
    }
    false
}

/// The roots that are elements and lie under no other root: a root under another is read with it.
pub(super) fn outermost(tree: &dyn Tree, roots: &[NodeId]) -> Vec<NodeId> {
    roots
        .iter()
        .copied()
        .filter(|r| tree.kind(*r) != NodeKind::Text && !ancestor_in(tree, *r, roots))
        .collect()
}

/// The text nodes under `roots`, in document order, each once.
fn collect(
    tree: &dyn Tree,
    roots: &[NodeId],
    leaves_out: impl Fn(NodeId) -> bool,
    keeps: impl Fn(NodeId) -> bool,
) -> Vec<NodeId> {
    let mut texts = Vec::new();
    'roots: for &root in roots {
        if ancestor_in(tree, root, roots) {
            continue;
        }
        let mut up = Some(root);
        while let Some(n) = up {
            if tree.is_element(n) && leaves_out(n) {
                continue 'roots;
            }
            up = tree.parent(n);
        }
        let end = tree.end(root);
        let mut n = root + 1;
        while n < end {
            match tree.kind(n) {
                NodeKind::Element if leaves_out(n) => {
                    n = tree.end(n);
                    continue;
                }
                NodeKind::Text if tree.parent(n).is_none_or(&keeps) => texts.push(n),
                _ => {}
            }
            n += 1;
        }
    }
    texts
}

/// The texts under `roots` a reader is shown.
pub(super) fn shown_texts(
    tree: &dyn Tree,
    roots: &[NodeId],
    excluded: &[NodeId],
    unshown: &[bool],
) -> Vec<NodeId> {
    collect(
        tree,
        roots,
        |n| is_unread(tree, n) || holds(excluded, n),
        |parent| !unshown[parent as usize],
    )
}

/// Every text under `roots` but those under an `excluded` element.
pub(super) fn all_texts(tree: &dyn Tree, roots: &[NodeId], excluded: &[NodeId]) -> Vec<NodeId> {
    collect(tree, roots, |n| holds(excluded, n), |_| true)
}

/// Every text under `roots` read as the page's: none under raw text or a kept template, shown or
/// hidden.
pub(super) fn read_texts(tree: &dyn Tree, roots: &[NodeId]) -> Vec<NodeId> {
    collect(tree, roots, |n| is_unread(tree, n), |_| true)
}

/// A text's characters as a page's script counts them (UTF-16 units), the space around it left out.
pub(super) fn characters(text: &str) -> usize {
    let text = text.trim();
    if text.is_ascii() {
        text.len()
    } else {
        text.encode_utf16().count()
    }
}

pub(super) fn count_characters(tree: &dyn Tree, texts: &[NodeId]) -> usize {
    texts.iter().map(|t| characters(tree.text(*t))).sum()
}

/// Every run of white space one space, the ends trimmed.
pub(super) fn squeeze(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The texts joined by spaces, squeezed.
pub(super) fn join(tree: &dyn Tree, texts: &[NodeId]) -> String {
    let mut out = String::new();
    for text in texts {
        for word in tree.text(*text).split_whitespace() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(word);
        }
    }
    out
}

/// Every text under `node`, as XPath's string value of it.
pub(super) fn content(tree: &dyn Tree, node: NodeId) -> String {
    if tree.kind(node) == NodeKind::Text {
        return tree.text(node).to_string();
    }
    (node + 1..tree.end(node))
        .map(|n| tree.text(n))
        .collect::<String>()
}

static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+").expect("compiles"));

/// The words of a text, in order, lower case: its runs of letters and digits.
pub(super) fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    each_word(text, |word| words.push(word.to_string()));
    words
}

/// Each word of a text, in order, lower case.
pub(super) fn each_word(text: &str, mut word: impl FnMut(&str)) {
    let lower = text.to_lowercase();
    WORD.find_iter(&lower).for_each(|m| word(m.as_str()));
}

pub(super) fn distinct_words(text: &str) -> usize {
    words(text).into_iter().collect::<HashSet<_>>().len()
}

/// The words of `text` that `other` does not hold, joined by spaces.
pub(super) fn words_not_in(text: &str, other: &str) -> String {
    let held: HashSet<String> = words(other).into_iter().collect();
    words(text)
        .into_iter()
        .filter(|w| !held.contains(w))
        .collect::<Vec<_>>()
        .join(" ")
}

/// What is no sentence a reader reads: markup, code, an address.
static NOT_PROSE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*<|https?://|[{};=]").expect("compiles"));
/// Words a string holds at least to be a sentence a reader reads.
const PROSE_WORDS: usize = 3;

/// A string's words when it is a sentence a reader reads, else none.
pub(super) fn prose_words(text: &str) -> Vec<String> {
    if NOT_PROSE.is_match(text) {
        return Vec::new();
    }
    let words = words(text);
    if words.len() >= PROSE_WORDS {
        words
    } else {
        Vec::new()
    }
}

/// The strings a JSON value holds, at any depth.
pub(super) fn json_strings(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::String(s) => out.push(s.clone()),
        serde_json::Value::Array(items) => items.iter().for_each(|v| json_strings(v, out)),
        serde_json::Value::Object(map) => map.values().for_each(|v| json_strings(v, out)),
        _ => {}
    }
}

/// The words of the sentences in the strings a JSON text holds; none when it does not parse.
pub(super) fn json_prose(text: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let mut strings = Vec::new();
    json_strings(&value, &mut strings);
    strings.iter().flat_map(|s| prose_words(s)).collect()
}

/// The string literals written in `code`, their quotes taken off and the common escapes read.
pub(super) fn string_literals(code: &str) -> Vec<String> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = code[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |at| i + 2 + at + 2);
            }
            quote @ (b'"' | b'\'' | b'`') => {
                let mut piece = String::new();
                let mut closed = false;
                let mut j = i + 1;
                while j < bytes.len() {
                    let c = bytes[j];
                    if c == b'\\' {
                        let next = code[j + 1..].chars().next();
                        match next {
                            Some('n') => piece.push('\n'),
                            Some('t') => piece.push('\t'),
                            Some('r') => piece.push('\r'),
                            Some('\n') | None => {}
                            Some(other) => piece.push(other),
                        }
                        j += 1 + next.map_or(0, char::len_utf8);
                        continue;
                    }
                    if c == quote {
                        closed = true;
                        j += 1;
                        break;
                    }
                    if c == b'\n' && quote != b'`' {
                        break;
                    }
                    if quote == b'`' && c == b'$' && bytes.get(j + 1) == Some(&b'{') {
                        // A substitution parts the template's text.
                        out.push(std::mem::take(&mut piece));
                        let mut depth = 1;
                        j += 2;
                        while j < bytes.len() && depth > 0 {
                            match bytes[j] {
                                b'{' => depth += 1,
                                b'}' => depth -= 1,
                                _ => {}
                            }
                            j += 1;
                        }
                        continue;
                    }
                    let ch = code[j..].chars().next().unwrap_or(' ');
                    piece.push(ch);
                    j += ch.len_utf8();
                }
                if closed {
                    out.push(piece);
                }
                i = j;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The words of the sentences in the string literals of `code`.
pub(super) fn script_prose(code: &str) -> Vec<String> {
    string_literals(code)
        .iter()
        .flat_map(|s| prose_words(s))
        .collect()
}

static WORD_RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+").expect("compiles"));
static ESCAPED_WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\[\p{L}\p{N}]").expect("compiles"));

/// The most words the sentences of `code`'s literals can hold, read in one pass with no lexer.
pub(super) fn most_prose_words(code: &str) -> usize {
    let mut words = 0;
    for span in code.split([';', '=']) {
        let Some(open) = span.find(['"', '\'', '`', '}']) else {
            continue;
        };
        let from = &span[open..];
        let Some(close) = from.rfind(['"', '\'', '`', '$']) else {
            continue;
        };
        if close < 1 {
            continue;
        }
        let area = &from[1..close];
        let runs = WORD_RUN.find_iter(area).count() + ESCAPED_WORD.find_iter(area).count();
        if runs >= PROSE_WORDS {
            words += runs;
        }
    }
    words
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/page/texts.rs"]
mod tests;
