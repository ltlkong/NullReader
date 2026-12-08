//! Lists as Markdown can write them.

use std::sync::LazyLock;

use regex::Regex;
use scraper::node::Element;

use super::controls::BETWEEN_CONTROLS;
use crate::tree::{Id, Kind, Tree};

/// The most digits CommonMark reads in an ordered list's number.
const MOST_NUMBER: u32 = 999_999_999;

/// How many characters of an item's words are read for its own number.
const NUMBER_WORDS_READ: usize = 24;

/// How many characters of an item's words are read for a separator the page draws.
const SEPARATOR_WORDS_READ: usize = 200;

/// Words of a list's item that are a separator the page draws between its items.
static ROW_SEPARATOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\p{P}\p{S}]+(?:\s|$)|(?:^|\s)[\p{P}\p{S}]+$").expect("compiles")
});

/// The number an ordered list starts at.
pub(super) fn start_of(tag: &str, element: &Element) -> u32 {
    if tag != "ol" {
        return 1;
    }
    let Some(written) = element.attr("start") else {
        return 1;
    };
    let written = written.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, digits) = match written.as_bytes().first() {
        Some(b'-') => (true, &written[1..]),
        Some(b'+') => (false, &written[1..]),
        _ => (false, written),
    };
    let digits = &digits[..digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len())];
    if digits.is_empty() {
        return 1;
    }
    if negative {
        return 0;
    }
    digits.parse::<u64>().map_or(MOST_NUMBER, |number| {
        number.min(u64::from(MOST_NUMBER)) as u32
    })
}

/// A list left: its children as its items, then the items as Markdown can write them, and a
/// numbered list whose items show their own numbers written as a bulleted one.
pub(super) fn written(tree: &mut Tree<'_>, list: Id) {
    let Kind::List { ordered, start } = *tree.kind(list) else {
        return;
    };
    let items = items_of(tree, list);
    let mut kept = Vec::with_capacity(items.len());
    for item in items {
        let children = tree.children(item);
        let Some(first) = children.iter().position(|&child| tree.shows_words(child)) else {
            continue;
        };
        let last = children
            .iter()
            .rposition(|&child| tree.shows_words(child))
            .unwrap_or(first);
        let content = &children[first..=last];
        if let Some(lists) = lists_alone_in(tree, content)
            && lists.iter().all(|&inner| matches!(tree.kind(inner), Kind::List { ordered: kind, .. } if *kind == ordered))
        {
            for inner in lists {
                kept.extend(tree.children(inner));
            }
            continue;
        }
        if content.len() != children.len() {
            tree.set_children(item, content);
            tree.update_holds(item);
        }
        kept.push(item);
    }
    let start = if ordered {
        start.min(MOST_NUMBER - (kept.len().saturating_sub(1) as u32).min(MOST_NUMBER))
    } else {
        start
    };
    if is_drawn_in_row(tree, &kept) {
        written_in_row(tree, list, &kept);
        return;
    }
    let ordered = ordered && !shows_own_numbers(tree, &kept, start);
    tree.set_children(list, &kept);
    tree.get_mut(list).kind = Kind::List { ordered, start };
    tree.update_holds(list);
}

/// Whether a list's items are drawn side by side.
fn is_drawn_in_row(tree: &Tree<'_>, items: &[Id]) -> bool {
    items.len() >= 2
        && items.iter().all(|&item| {
            let node = tree.get(item);
            node.in_line && !node.holds.block
        })
}

/// A list drawn in a row written as the page draws it, one line.
fn written_in_row(tree: &mut Tree<'_>, list: Id, items: &[Id]) {
    let separated = items
        .iter()
        .any(|&item| ROW_SEPARATOR.is_match(tree.leading_words(item, SEPARATOR_WORDS_READ).trim()));
    let mut line = Vec::new();
    for (at, &item) in items.iter().enumerate() {
        if at > 0 {
            line.push(if separated {
                tree.make(Kind::Space)
            } else {
                tree.make(Kind::Words(BETWEEN_CONTROLS.to_string()))
            });
        }
        line.extend(tree.children(item));
    }
    tree.set_children(list, &line);
    tree.get_mut(list).kind = if tree.get(list).in_line {
        Kind::Span
    } else {
        Kind::Block
    };
    tree.update_holds(list);
}

/// A list's children as its items.
fn items_of(tree: &mut Tree<'_>, list: Id) -> Vec<Id> {
    let mut items = Vec::new();
    let mut run = Vec::new();
    let mut left: Vec<Id> = tree.children(list).into_iter().rev().collect();
    while let Some(node) = left.pop() {
        let child = tree.get(node);
        let is_list = matches!(child.kind, Kind::List { .. });
        if matches!(child.kind, Kind::Item) {
            item_of_run(tree, &mut run, &mut items);
            items.push(node);
        } else if !is_list && child.holds.item {
            item_of_run(tree, &mut run, &mut items);
            left.extend(tree.children(node).into_iter().rev());
        } else if child.kind.is_block() || child.holds.block {
            item_of_run(tree, &mut run, &mut items);
            run.push(node);
            item_of_run(tree, &mut run, &mut items);
        } else {
            run.push(node);
        }
    }
    item_of_run(tree, &mut run, &mut items);
    items
}

/// A run of a list's children that are no items made an item, when it holds words.
fn item_of_run(tree: &mut Tree<'_>, run: &mut Vec<Id>, items: &mut Vec<Id>) {
    if run.iter().any(|&node| tree.shows_words(node)) {
        let item = tree.make(Kind::Item);
        tree.set_children(item, run);
        tree.update_holds(item);
        items.push(item);
    }
    run.clear();
}

/// The lists the nodes hold when they hold words in nothing else.
pub(super) fn lists_alone_in(tree: &Tree<'_>, nodes: &[Id]) -> Option<Vec<Id>> {
    let mut lists = Vec::new();
    let mut left: Vec<Id> = nodes.iter().rev().copied().collect();
    while let Some(node) = left.pop() {
        if !tree.shows_words(node) {
            continue;
        }
        match tree.kind(node) {
            Kind::List { .. } => lists.push(node),
            Kind::Block | Kind::Span => left.extend(tree.children(node).into_iter().rev()),
            _ => return None,
        }
    }
    Some(lists)
}

/// An item in no list: when it holds nothing but lists, they stand in its place.
pub(super) fn lift_lists_of_lone_item(tree: &mut Tree<'_>, item: Id) {
    let children = tree.children(item);
    if let Some(lists) = lists_alone_in(tree, &children) {
        tree.replace_with(item, &lists);
    }
}

/// Whether a numbered list's items show their own numbers.
fn shows_own_numbers(tree: &Tree<'_>, items: &[Id], start: u32) -> bool {
    items.len() >= 2
        && items.iter().enumerate().all(|(at, &item)| {
            let number = (u64::from(start) + at as u64).to_string();
            let words = tree.leading_words(item, NUMBER_WORDS_READ);
            words.strip_prefix(number.as_str()).is_some_and(|rest| {
                let rest = rest.strip_prefix(['.', ')']).unwrap_or(rest);
                rest.is_empty() || rest.starts_with(char::is_whitespace)
            })
        })
}

#[cfg(test)]
#[path = "../../tests/unit/clean/lists.rs"]
mod tests;
