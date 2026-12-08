//! Field names: from what the markup says about a slot when it says something, from table headers
//! for tables, otherwise `field_N` by position.

use std::collections::HashSet;

use crate::page::RecordsSeed;
use crate::parsers::records::names::{collapse, slug_name};
use crate::parsers::records::shape::{FieldKind, NamedBy};
use page_reading::{Dom, segments};

/// What the markup between a slot and its item root says the slot is.
pub(crate) fn markup_hint(
    dom: &Dom<'_>,
    node: usize,
    member_root: usize,
    seed: &RecordsSeed,
) -> Option<String> {
    let own_text = dom.node(node).text_len as f64;
    for a in dom.ancestors(node) {
        let ancestor_text = dom.node(a).text_len as f64;
        if a != node && own_text < seed.hint_text_share * ancestor_text {
            break;
        }
        if a != member_root || a == node {
            let e = dom.node(a).el.value();
            if let Some(prop) = e
                .attr("itemprop")
                .and_then(|p| p.split_ascii_whitespace().next())
            {
                return slug_name(prop, seed.name_most_characters);
            }
            if let Some(id) = seed.test_id_attributes.iter().find_map(|t| e.attr(t)) {
                return slug_name(id, seed.name_most_characters);
            }
            if e.name() == "time" || e.attr("datetime").is_some() {
                return Some("date".into());
            }
            let words: Vec<String> = e
                .attr("class")
                .into_iter()
                .chain(e.id())
                .flat_map(segments)
                .collect();
            if let Some(name) = keyword(&words, seed) {
                return Some(name.to_string());
            }
        }
        if a == node
            && let Some(label) = preceding_label(dom, node, seed)
        {
            return Some(label);
        }
        if a == member_root {
            break;
        }
    }
    None
}

/// Text right before a slot that labels it: "by" before a user link, "Price:" before a value.
fn preceding_label(dom: &Dom<'_>, node: usize, seed: &RecordsSeed) -> Option<String> {
    let prev = dom.node(node).el.prev_sibling()?;
    let text = collapse(prev.value().as_text()?).to_lowercase();
    let last = text.rsplit(['|', '\u{00B7}', ',', ';']).next()?.trim();
    let by_author = seed.author_labels.iter().any(|label| {
        last == label
            || last
                .strip_suffix(label.as_str())
                .is_some_and(|before| before.ends_with(' '))
    });
    if by_author {
        return Some("author".into());
    }
    let label = last.strip_suffix(':')?.trim();
    if label.is_empty() || label.chars().count() > seed.label_most_characters {
        return None;
    }
    keyword(&segments(label), seed)
        .map(str::to_string)
        .or_else(|| slug_name(label, seed.name_most_characters))
}

/// The field the first of the seed's field words names, a whole word of `words`; else, of those
/// long enough, a part of one at its start or end.
fn keyword<'s>(words: &[String], seed: &'s RecordsSeed) -> Option<&'s str> {
    let field_words = &seed.field_words;
    let exact = field_words
        .iter()
        .find(|(k, _)| words.iter().any(|w| w == k));
    let fuzzy = || {
        field_words.iter().find(|(k, _)| {
            k.len() >= seed.part_word_least_characters
                && words
                    .iter()
                    .any(|w| w.starts_with(k.as_str()) || w.ends_with(k.as_str()))
        })
    };
    exact.or_else(fuzzy).map(|(_, name)| name.as_str())
}

/// What naming needs to know about one column.
pub(crate) struct ColumnSpec {
    pub kind: FieldKind,
    pub hint: Option<String>,
    pub main_link: bool,
}

/// Names for item-list columns, in column order.
pub(crate) fn name_columns(cols: &[ColumnSpec]) -> Vec<(String, NamedBy)> {
    let first_of = |kind: FieldKind| cols.iter().position(|c| c.kind == kind);
    let (title, image) = (first_of(FieldKind::Title), first_of(FieldKind::Image));
    let names = cols.iter().enumerate().map(|(i, c)| {
        if Some(i) == title {
            ("title".to_string(), NamedBy::Markup)
        } else if Some(i) == image {
            ("image".to_string(), NamedBy::Markup)
        } else if c.main_link {
            ("link".to_string(), NamedBy::Markup)
        } else if let Some(hint) = &c.hint {
            (hint.clone(), NamedBy::Markup)
        } else {
            (format!("field_{}", i + 1), NamedBy::Position)
        }
    });
    uniquify(names.collect())
}

/// Names for table columns from their header text.
pub(crate) fn name_headers(headers: &[String], seed: &RecordsSeed) -> Vec<(String, NamedBy)> {
    let names =
        headers
            .iter()
            .enumerate()
            .map(|(i, h)| match slug_name(h, seed.name_most_characters) {
                Some(name) => (name, NamedBy::Header),
                None => (format!("field_{}", i + 1), NamedBy::Position),
            });
    uniquify(names.collect())
}

/// Later duplicates get `_2`, `_3`, ...
fn uniquify(names: Vec<(String, NamedBy)>) -> Vec<(String, NamedBy)> {
    let mut taken: HashSet<String> = HashSet::new();
    names
        .into_iter()
        .map(|(name, by)| {
            let mut candidate = name.clone();
            let mut n = 2;
            while !taken.insert(candidate.clone()) {
                candidate = format!("{name}_{n}");
                n += 1;
            }
            (candidate, by)
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../../tests/unit/parsers/records/fields/naming.rs"]
mod tests;
