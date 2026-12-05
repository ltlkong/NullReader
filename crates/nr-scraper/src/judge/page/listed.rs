//! A list the page's own data names but does not draw.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::texts::{each_word, prose_words};

/// The least objects an array holds to be read as a list, and the least distinct names a key of it
/// gives.
const LEAST_ITEMS: usize = 5;
/// The longest string read as an item's name.
const LONGEST_NAME: usize = 300;
/// The least ids an array holds to be read as a list of ids.
const LEAST_IDS: usize = 10;
/// The least of a list's ids the page draws for the list to be of things the page draws.
const LEAST_DRAWN: usize = 3;

/// A date and time written as data: a value, not a name.
static DATE_TIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d{4}-\d\d-\d\dT").expect("compiles"));
static LETTER_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}{2,}").expect("compiles"));
/// An id: 6 to 40 letters, digits, `_` and `-`.
static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w-]{6,40}$").expect("compiles"));
static DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").expect("compiles"));

/// A text as its words, spaced, one space at each end: a name is shown where its words stand in a
/// row.
fn word_line(text: &str) -> String {
    let mut line = String::with_capacity(text.len() + 2);
    line.push(' ');
    each_word(text, |word| {
        line.push_str(word);
        line.push(' ');
    });
    line
}

/// An item's name: a string of words a reader reads, two of them of letters, not too long, no date.
fn name_of(value: &Value) -> Option<&str> {
    let text = value.as_str()?;
    let named = text.encode_utf16().count() <= LONGEST_NAME
        && text.trim().contains(char::is_whitespace)
        && !DATE_TIME.is_match(text)
        && !prose_words(text).is_empty()
        && LETTER_RUN.find_iter(text).count() >= 2;
    named.then_some(text)
}

/// The lists in a JSON value, at any depth.
fn lists_in(value: &Value, found: &mut Vec<Vec<Vec<String>>>) {
    match value {
        Value::Array(items) => {
            if items.len() >= LEAST_ITEMS && items.iter().all(Value::is_object) {
                let items: Vec<&serde_json::Map<String, Value>> = items
                    .iter()
                    .filter_map(Value::as_object)
                    .map(|one| one.get("item").and_then(Value::as_object).unwrap_or(one))
                    .collect();
                let by_key = items[0]
                    .keys()
                    .filter(|key| items.iter().all(|item| item.contains_key(*key)))
                    .map(|key| {
                        let mut names: Vec<String> = Vec::new();
                        for name in items.iter().filter_map(|item| name_of(&item[key])) {
                            let line = word_line(name);
                            if !names.contains(&line) {
                                names.push(line);
                            }
                        }
                        names
                    })
                    .filter(|names| names.len() >= LEAST_ITEMS)
                    .collect();
                found.push(by_key);
            }
            for one in items {
                lists_in(one, found);
            }
        }
        Value::Object(map) => map.values().for_each(|one| lists_in(one, found)),
        _ => {}
    }
}

/// Each list in `json_texts` as how many of its item names `shown_text` does not show, and how many
/// it does.
pub(crate) fn listed_names(json_texts: &[String], shown_text: &str) -> Vec<(usize, usize)> {
    let shown = word_line(shown_text);
    let mut lists = Vec::new();
    for text in json_texts {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            lists_in(&value, &mut lists);
        }
    }
    let mut found = Vec::new();
    for list in lists {
        let mut best: Option<(usize, usize)> = None;
        for names in &list {
            let held = names.iter().filter(|n| shown.contains(n.as_str())).count();
            if best.is_none_or(|(_, kept)| held > kept) {
                best = Some((names.len(), held));
            }
        }
        if let Some((all, held)) = best {
            found.push((all - held, held));
        }
    }
    found
}

/// The most item names one list in `json_texts` holds that `shown_text` does not show, among the
/// lists with at least `unshown_per_shown` names not shown for each one shown.
pub(crate) fn unshown_listed(
    json_texts: &[String],
    shown_text: &str,
    unshown_per_shown: f64,
) -> f64 {
    listed_names(json_texts, shown_text)
        .into_iter()
        .filter(|(unshown, held)| *unshown as f64 >= unshown_per_shown * *held as f64)
        .map(|(unshown, _)| unshown)
        .max()
        .unwrap_or(0) as f64
}

fn id_of(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let is_id =
        ID.is_match(&text) && text.bytes().any(|b| b.is_ascii_digit()) && !DATE.is_match(&text);
    is_id.then_some(text)
}

/// The lists of ids in a JSON value, at any depth.
fn id_lists_in(value: &Value, found: &mut Vec<Vec<String>>) {
    match value {
        Value::Array(items) => {
            let ids: Vec<String> = items.iter().filter_map(id_of).collect();
            let mut distinct: Vec<String> = Vec::new();
            for id in &ids {
                if !distinct.contains(id) {
                    distinct.push(id.clone());
                }
            }
            if ids.len() == items.len() && distinct.len() >= LEAST_IDS {
                found.push(distinct);
            } else {
                for one in items {
                    id_lists_in(one, found);
                }
            }
        }
        Value::Object(map) => map.values().for_each(|one| id_lists_in(one, found)),
        _ => {}
    }
}

/// The most ids one list in `json_texts` holds that are no attribute value of the page, among the
/// lists of which the page draws [`LEAST_DRAWN`] or more and that hold at least `undrawn_per_drawn`
/// not drawn for each one drawn.
pub(crate) fn undrawn_listed_ids(
    json_texts: &[String],
    attribute_values: impl FnOnce() -> HashSet<String>,
    undrawn_per_drawn: f64,
) -> f64 {
    let mut lists = Vec::new();
    for text in json_texts {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            id_lists_in(&value, &mut lists);
        }
    }
    if lists.is_empty() {
        return 0.0;
    }
    let values = attribute_values();
    let mut most = 0;
    for ids in lists {
        let drawn = ids.iter().filter(|id| values.contains(*id)).count();
        let undrawn = ids.len() - drawn;
        if drawn >= LEAST_DRAWN && undrawn as f64 >= undrawn_per_drawn * drawn as f64 {
            most = most.max(undrawn);
        }
    }
    most as f64
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/page/listed.rs"]
mod tests;
