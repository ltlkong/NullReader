//! Structural labels: a node's tag plus a stable stem of its first class.

use std::collections::HashMap;

/// Longest class stem kept; longer class names are generated noise.
const MAX_STEM_LEN: usize = 40;

/// Stem of the first class token.
pub fn class_stem(class_attr: Option<&str>) -> String {
    let Some(first) = class_attr.and_then(|c| c.split_ascii_whitespace().next()) else {
        return String::new();
    };
    let mut stem = String::new();
    for segment in first.split(['-', '_']).filter(|s| !s.is_empty()) {
        if segment.bytes().any(|b| b.is_ascii_digit()) {
            continue;
        }
        if !stem.is_empty() {
            stem.push('-');
        }
        stem.push_str(&segment.to_ascii_lowercase());
        if stem.len() >= MAX_STEM_LEN {
            break;
        }
    }
    stem
}

/// Interns `tag.stem` strings to small integers for cheap comparison and hashing.
#[derive(Debug, Default)]
pub(crate) struct Labels {
    ids: HashMap<String, u32>,
}

impl Labels {
    /// The label of `tag` with the class stem `stem`.
    pub(crate) fn intern(&mut self, tag: &str, stem: &str) -> u32 {
        let key = if stem.is_empty() {
            tag.to_string()
        } else {
            format!("{tag}.{stem}")
        };
        let next = self.ids.len() as u32;
        *self.ids.entry(key).or_insert(next)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/dom/labels.rs"]
mod tests;
