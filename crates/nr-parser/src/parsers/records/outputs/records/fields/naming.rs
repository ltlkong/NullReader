//! Field names: from what the markup says about a slot when it says something, from table headers
//! for tables, otherwise `field_N` by position.

use std::collections::HashSet;

use crate::parsers::records::helpers::names::slug_name;
use crate::parsers::records::helpers::text::collapse;
use crate::parsers::records::outputs::records::shape::{FieldKind, NamedBy};
use page_reading::{Dom, segments};

/// Attributes test suites use to address elements.
const TEST_ID_ATTRIBUTES: &[&str] = &["data-testid", "data-test", "data-qa", "data-test-id"];

/// Class/id words and the field they name, in priority order.
const KEYWORDS: &[(&str, &str)] = &[
    ("price", "price"),
    ("cost", "price"),
    ("amount", "price"),
    ("subtitle", "subtitle"),
    ("title", "title"),
    ("headline", "title"),
    ("heading", "title"),
    ("rating", "rating"),
    ("stars", "rating"),
    ("author", "author"),
    ("byline", "author"),
    ("user", "author"),
    ("username", "author"),
    ("description", "description"),
    ("desc", "description"),
    ("summary", "description"),
    ("excerpt", "description"),
    ("snippet", "description"),
    ("abstract", "description"),
    ("date", "date"),
    ("time", "date"),
    ("published", "date"),
    ("posted", "date"),
    ("age", "date"),
    ("brand", "brand"),
    ("category", "category"),
    ("tag", "tags"),
    ("tags", "tags"),
    ("comment", "comments"),
    ("comments", "comments"),
    ("review", "reviews"),
    ("reviews", "reviews"),
    ("score", "score"),
    ("points", "score"),
    ("votes", "score"),
    ("location", "location"),
    ("address", "location"),
    ("city", "location"),
    ("availability", "availability"),
    ("stock", "availability"),
    ("instock", "availability"),
    ("discount", "discount"),
    ("rank", "rank"),
    ("duration", "duration"),
    ("views", "views"),
    ("name", "title"),
];

/// Keywords this short only match a whole segment (`age` in `page` is not a date).
const MIN_FUZZY_KEYWORD_LEN: usize = 4;

/// Share of an ancestor's text the slot must carry for the ancestor's markup to name it.
const HINT_TEXT_SHARE: f64 = 0.6;

/// What the markup between a slot and its item root says the slot is.
pub(crate) fn markup_hint(dom: &Dom<'_>, node: usize, member_root: usize) -> Option<String> {
    let own_text = dom.node(node).text_len as f64;
    for a in dom.ancestors(node) {
        let ancestor_text = dom.node(a).text_len as f64;
        if a != node && own_text < HINT_TEXT_SHARE * ancestor_text {
            break;
        }
        if a != member_root || a == node {
            let e = dom.node(a).el.value();
            if let Some(prop) = e
                .attr("itemprop")
                .and_then(|p| p.split_ascii_whitespace().next())
            {
                return slug_name(prop);
            }
            if let Some(id) = TEST_ID_ATTRIBUTES.iter().find_map(|t| e.attr(t)) {
                return slug_name(id);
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
            if let Some(name) = keyword(&words) {
                return Some(name.to_string());
            }
        }
        if a == node
            && let Some(label) = preceding_label(dom, node)
        {
            return Some(label);
        }
        if a == member_root {
            break;
        }
    }
    None
}

/// Longest text before a slot that still reads as its label.
const MAX_LABEL_CHARS: usize = 24;

/// Text right before a slot that labels it: "by" before a user link, "Price:" before a value.
fn preceding_label(dom: &Dom<'_>, node: usize) -> Option<String> {
    let prev = dom.node(node).el.prev_sibling()?;
    let text = collapse(prev.value().as_text()?).to_lowercase();
    let last = text.rsplit(['|', '\u{00B7}', ',', ';']).next()?.trim();
    if last == "by" || last.ends_with(" by") {
        return Some("author".into());
    }
    let label = last.strip_suffix(':')?.trim();
    if label.is_empty() || label.chars().count() > MAX_LABEL_CHARS {
        return None;
    }
    keyword(&segments(label))
        .map(str::to_string)
        .or_else(|| slug_name(label))
}

fn keyword(words: &[String]) -> Option<&'static str> {
    let exact = KEYWORDS.iter().find(|(k, _)| words.iter().any(|w| w == k));
    let fuzzy = || {
        KEYWORDS.iter().find(|(k, _)| {
            k.len() >= MIN_FUZZY_KEYWORD_LEN
                && words.iter().any(|w| w.starts_with(k) || w.ends_with(k))
        })
    };
    exact.or_else(fuzzy).map(|(_, name)| *name)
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
pub(crate) fn name_headers(headers: &[String]) -> Vec<(String, NamedBy)> {
    let names = headers.iter().enumerate().map(|(i, h)| match slug_name(h) {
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
#[path = "../../../../../../tests/unit/parsers/records/outputs/records/fields/naming.rs"]
mod tests;
