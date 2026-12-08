//! Which links go to the next and previous page (`parts.yaml` `paging`), first match wins.

use std::collections::{BTreeMap, HashSet};

use doc_markdown::{Element, ElementId};

use super::PageParts;
use crate::page::seed::PagingSeed;
use page_reading::collapsed;

/// The page a link leads to beside the page it is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Paging {
    /// The page after this one.
    Next,
    /// The page before this one.
    Previous,
}

impl Paging {
    /// The page `rel` tokens name: `next`, else `prev` or `previous`; none for any other.
    pub(crate) fn of_rel<'a>(rel: impl IntoIterator<Item = &'a str>) -> Option<Paging> {
        let mut previous = false;
        for token in rel {
            match token {
                "next" => return Some(Paging::Next),
                "prev" | "previous" => previous = true,
                _ => {}
            }
        }
        previous.then_some(Paging::Previous)
    }

    /// The page a link labelled `number` leads to beside the pager's current page `current`.
    fn of_number(number: u32, current: u32) -> Option<Paging> {
        if current.checked_add(1) == Some(number) {
            Some(Paging::Next)
        } else if number.checked_add(1) == Some(current) {
            Some(Paging::Previous)
        } else {
            None
        }
    }
}

/// A link of a page as the paging reads it: the element, its label and its `rel` tokens, lower
/// case.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageLink<'a> {
    /// The link's element.
    pub element: Element<'a>,
    /// What the page shows of the link, else the name it is read out by.
    pub label: &'a str,
    /// Its `rel` tokens, lower case.
    pub rel: &'a [String],
}

/// Arrows a label points to the next page with; a label of these alone leads there.
const NEXT_ARROWS: &[char] = &['›', '»', '→', '>', '⟩', '⇒'];
/// Arrows a label points to the previous page with.
const PREVIOUS_ARROWS: &[char] = &['‹', '«', '←', '<', '⟨', '⇐'];

/// The longest page number a pager writes, in digits.
const PAGE_NUMBER_DIGITS: usize = 6;

/// The words of the next and the previous page's labels, each as words are compared (`compared`).
#[derive(Debug)]
pub(super) struct PagingWords {
    next: HashSet<String>,
    previous: HashSet<String>,
}

impl PagingWords {
    /// The words `seed` writes; refused when one is blank or is both the next page's and the
    /// previous page's.
    pub(super) fn compile(seed: PagingSeed) -> Result<Self, String> {
        let next = words_of(&seed.next, "next")?;
        let previous = words_of(&seed.previous, "previous")?;
        if let Some(both) = next.intersection(&previous).next() {
            return Err(format!(
                "parts.yaml: paging: {both:?} is both the next page's and the previous page's"
            ));
        }
        Ok(Self { next, previous })
    }

    /// The page a link's label names: by arrows alone, else by its words with the arrows taken off.
    fn of_label(&self, label: &str) -> Option<Paging> {
        let mut shown = label.chars().filter(|c| !c.is_whitespace()).peekable();
        if shown.peek().is_some() {
            let shown: Vec<char> = shown.collect();
            if shown.iter().all(|c| NEXT_ARROWS.contains(c)) {
                return Some(Paging::Next);
            }
            if shown.iter().all(|c| PREVIOUS_ARROWS.contains(c)) {
                return Some(Paging::Previous);
            }
        }
        let words: String = label
            .chars()
            .map(|c| {
                if NEXT_ARROWS.contains(&c) || PREVIOUS_ARROWS.contains(&c) {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        let words = compared(&words);
        if self.next.contains(&words) {
            Some(Paging::Next)
        } else if self.previous.contains(&words) {
            Some(Paging::Previous)
        } else {
            None
        }
    }
}

impl PageParts {
    /// The page each of a page's links leads to beside it, in their order.
    pub(crate) fn paging(&self, links: &[PageLink<'_>]) -> Vec<Option<Paging>> {
        let mut paging: Vec<Option<Paging>> = links
            .iter()
            .map(|link| Paging::of_rel(link.rel.iter().map(String::as_str)))
            .collect();
        by_pager_numbers(links, &mut paging);
        for (link, paging) in links.iter().zip(&mut paging) {
            if paging.is_none() {
                *paging = self.paging.of_label(link.label);
            }
        }
        paging
    }

    /// The page a label alone names beside the page it is on.
    pub(crate) fn paging_of_label(&self, label: &str) -> Option<Paging> {
        self.paging.of_label(label)
    }
}

/// Marks the links beside each page number a pager marks current.
fn by_pager_numbers(links: &[PageLink<'_>], paging: &mut [Option<Paging>]) {
    let numbered: Vec<(usize, u32)> = links
        .iter()
        .enumerate()
        .filter_map(|(at, link)| page_number(link.label).map(|number| (at, number)))
        .collect();
    let Some(&(first, _)) = numbered.first() else {
        return;
    };
    // The elements around each numbered link.
    let around: Vec<HashSet<ElementId>> = numbered
        .iter()
        .map(|&(at, _)| ancestors(links[at].element).map(|up| up.id()).collect())
        .collect();
    let mut root = links[first].element;
    while let Some(parent) = root.parent() {
        root = parent;
    }
    let mut left = vec![root];
    while let Some(current) = left.pop() {
        let next = left.len();
        left.extend(current.children());
        left[next..].reverse();
        let Some(value) = current.attr("aria-current") else {
            continue;
        };
        if value == "false" {
            continue;
        }
        let Some(number) = page_number(&collapsed(current.text())) else {
            continue;
        };
        for block in ancestors(current) {
            let block = block.id();
            let near: Vec<usize> = numbered
                .iter()
                .zip(&around)
                .filter(|&(&(at, _), around)| {
                    links[at].element.id() != current.id() && around.contains(&block)
                })
                .map(|(&(at, _), _)| at)
                .collect();
            if near.is_empty() {
                continue;
            }
            for at in near {
                if paging[at].is_none()
                    && let Some(link_number) = page_number(links[at].label)
                {
                    paging[at] = Paging::of_number(link_number, number);
                }
            }
            break;
        }
    }
}

/// The elements around an element, its parent first.
fn ancestors(element: Element<'_>) -> impl Iterator<Item = Element<'_>> {
    std::iter::successors(element.parent(), doc_markdown::Element::parent)
}

/// The page number a label is.
fn page_number(label: &str) -> Option<u32> {
    let label = label.trim();
    if label.is_empty()
        || label.len() > PAGE_NUMBER_DIGITS
        || !label.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    label.parse().ok()
}

/// The words of every language of `paging.<written>`, as they are compared; refused when one is
/// blank.
fn words_of(
    by_language: &BTreeMap<String, Vec<String>>,
    written: &str,
) -> Result<HashSet<String>, String> {
    let mut words = HashSet::new();
    for (language, of_language) in by_language {
        for word in of_language {
            let word = compared(word);
            if word.is_empty() {
                return Err(format!(
                    "parts.yaml: paging.{written}.{language}: a blank word"
                ));
            }
            words.insert(word);
        }
    }
    Ok(words)
}

/// A text as words are compared: lower case, each run of white space one space, none at the ends.
fn compared(text: &str) -> String {
    collapsed([text]).to_lowercase()
}
