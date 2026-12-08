//! Sibling cards with the same feature keys in the same order, written as one comparison table.

use std::collections::HashSet;
use std::sync::LazyLock;

use ego_tree::NodeRef;
use regex::Regex;
use scraper::Node;

use super::super::images;
use super::is_table;
use super::view::{View, child_elements, written};
use crate::address::{image_written, link_address, written_form};
use crate::read::elements::html_tag;
use crate::read::{IdMap, Reading};
use crate::text::{collapsed, holds_words};

/// The most characters a card's name takes on one line: a plan's name (`Production`), not a
/// sentence.
const TITLE_MOST_CHARACTERS: usize = 40;

/// The most characters a feature row takes on one line.
const FEATURE_MOST_CHARACTERS: usize = 120;

/// The minimum share of a card's distinct words held by its name and feature rows for it to be a
/// column.
const CARD_WORDS_WRITTEN_LEAST: f64 = 0.6;

/// A leading value in a feature row parted from its key.
static LEADING_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:[$€£]\s*)?(?:[0-9][0-9,]*(?:\.[0-9]+)?(?:\s*[–-]\s*(?:[$€£]\s*)?[0-9][0-9,]*(?:\.[0-9]+)?)?)\s+",
    )
    .expect("a pattern")
});

/// A run of letters or digits: a word as the cards' words are compared.
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+").expect("a pattern"));

/// A name that names something: it holds a letter (a price's `$` alone, or a number, names no
/// column).
static NAMING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}").expect("a pattern"));

type Element<'a> = NodeRef<'a, Node>;

/// A feature row: its key, its value, and its element.
#[derive(Clone)]
struct Feature<'a> {
    key: String,
    value: String,
    element: Element<'a>,
}

impl Feature<'_> {
    fn is_parted(&self) -> bool {
        self.key != self.value
    }
}

/// The feature rows under the elements asked of, kept by element.
#[derive(Default)]
pub(super) struct FeatureRows<'a> {
    /// The runs found, each two feature rows or more.
    runs: Vec<Vec<Feature<'a>>>,
    /// Each element's best run under it, by its place in `runs`; none where it holds no run.
    best: IdMap<Option<usize>>,
}

/// A card read as a column.
struct Card<'a> {
    item: Element<'a>,
    features: Vec<Feature<'a>>,
    /// The keys in order, joined, for comparing cards.
    keys: String,
}

/// A run of cards written as one table.
pub(super) struct Run<'a> {
    /// The cards, in page order: each a column, headed by all it shows but its feature rows.
    pub(super) items: Vec<Element<'a>>,
    /// Each card's feature rows, which its head leaves out.
    pub(super) features: Vec<Vec<Element<'a>>>,
    /// A row a key: the key, then each card's value.
    pub(super) rows: Vec<Vec<String>>,
}

fn shown_children<'a>(reading: &Reading<'_>, element: Element<'a>) -> Vec<Element<'a>> {
    child_elements(element)
        .map(|(child, _)| child)
        .filter(|&child| written(reading, child))
        .collect()
}

/// The runs of `parent`'s children read as comparison tables, in page order.
pub(super) fn runs_in<'a>(
    reading: &Reading<'a>,
    view: &mut View,
    rows: &mut FeatureRows<'a>,
    parent: Element<'a>,
) -> Vec<Run<'a>> {
    let mut runs = Vec::new();
    let mut run: Vec<Card<'a>> = Vec::new();
    let end = |run: &mut Vec<Card<'a>>, runs: &mut Vec<Run<'a>>| {
        if run.len() >= 2 {
            runs.push(table_of(std::mem::take(run)));
        }
        run.clear();
    };
    for node in parent.children() {
        match node.value() {
            Node::Text(text) => {
                if holds_words(&text.text) && reading.text_shown(node) {
                    end(&mut run, &mut runs);
                }
            }
            Node::Element(element) => {
                if !written(reading, node) {
                    continue;
                }
                let card = (element.attr("role") != Some("tabpanel"))
                    .then(|| card_of(reading, view, rows, node))
                    .flatten();
                let differs = card
                    .as_ref()
                    .is_some_and(|card| run.first().is_some_and(|first| first.keys != card.keys));
                match card {
                    Some(card) => {
                        if differs {
                            end(&mut run, &mut runs);
                        }
                        run.push(card);
                    }
                    None => end(&mut run, &mut runs),
                }
            }
            _ => {}
        }
    }
    end(&mut run, &mut runs);
    runs
}

/// An item as a card: a name and two feature rows or more, one at least parting a value from its
/// key, that hold most of what the item shows, and no table or form under it (no GFM cell holds
/// one).
fn card_of<'a>(
    reading: &Reading<'_>,
    view: &mut View,
    rows: &mut FeatureRows<'a>,
    item: Element<'a>,
) -> Option<Card<'a>> {
    let features = rows.best_under(reading, view, item)?;
    // A chart's ticks (`0%`, `20%`) are one-line siblings with no value parted from a key.
    if !features.iter().any(Feature::is_parted) {
        return None;
    }
    let title = title_of(reading, view, item, features)?;
    if !writes_most_of(reading, item, &title, features) || holds_table_or_form(reading, item) {
        return None;
    }
    let keys = features
        .iter()
        .map(|feature| feature.key.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Some(Card {
        item,
        features: features.to_vec(),
        keys,
    })
}

impl<'a> FeatureRows<'a> {
    /// The best run of sibling feature rows under `card`.
    fn best_under(
        &mut self,
        reading: &Reading<'_>,
        view: &mut View,
        card: Element<'a>,
    ) -> Option<&[Feature<'a>]> {
        let mut left = vec![(card, false)];
        while let Some((at, children_known)) = left.pop() {
            if self.best.contains_key(&at.id()) {
                continue;
            }
            let children = shown_children(reading, at);
            if !children_known {
                left.push((at, true));
                left.extend(
                    children
                        .iter()
                        .filter(|child| !self.best.contains_key(&child.id()))
                        .map(|&child| (child, false)),
                );
                continue;
            }
            let mut best = None;
            for run in own_runs(reading, view, &children) {
                if is_better(&run, best.map(|at: usize| self.runs[at].as_slice())) {
                    best = Some(self.runs.len());
                }
                self.runs.push(run);
            }
            for child in children.iter().rev() {
                if let Some(under) = self.best[&child.id()]
                    && is_better(&self.runs[under], best.map(|at| self.runs[at].as_slice()))
                {
                    best = Some(under);
                }
            }
            self.best.insert(at.id(), best);
        }
        self.best[&card.id()].map(|at| self.runs[at].as_slice())
    }
}

/// The runs of feature rows an element's shown `children` make, in order.
fn own_runs<'a>(
    reading: &Reading<'_>,
    view: &mut View,
    children: &[Element<'a>],
) -> Vec<Vec<Feature<'a>>> {
    let mut runs = Vec::new();
    let mut rows: Vec<Feature<'a>> = Vec::new();
    let close = |rows: &mut Vec<Feature<'a>>, runs: &mut Vec<Vec<Feature<'a>>>| {
        if rows.len() >= 2 {
            runs.push(std::mem::take(rows));
        }
        rows.clear();
    };
    for &child in children {
        let words = view
            .words_up_to(reading, child, FEATURE_MOST_CHARACTERS)
            .unwrap_or("");
        match feature_of(words, child).filter(|_| !shows_image_or_link(reading, child)) {
            Some(feature) => rows.push(feature),
            None => close(&mut rows, &mut runs),
        }
    }
    close(&mut rows, &mut runs);
    runs
}

/// Whether `rows` replace `best`: more rows parting a value win; else the longer, or as long.
fn is_better(rows: &[Feature<'_>], best: Option<&[Feature<'_>]>) -> bool {
    let Some(best) = best else {
        return true;
    };
    let parted = |list: &[Feature<'_>]| list.iter().filter(|row| row.is_parted()).count();
    if parted(rows) != parted(best) {
        return parted(rows) > parted(best);
    }
    rows.len() >= best.len()
}

/// A feature row's key and value.
fn feature_of<'a>(words: &str, element: Element<'a>) -> Option<Feature<'a>> {
    let line = collapsed(words);
    if line.is_empty() {
        return None;
    }
    if let Some(led) = LEADING_VALUE.find(&line) {
        let key = line[led.end()..].trim();
        if key.is_empty() {
            return None;
        }
        return Some(Feature {
            key: key.to_owned(),
            value: led.as_str().trim().to_owned(),
            element,
        });
    }
    Some(Feature {
        key: line.clone(),
        value: line,
        element,
    })
}

/// A card's name: the first short one-line label under it, with no such label under it, that is no
/// feature row's words and names something.
fn title_of(
    reading: &Reading<'_>,
    view: &mut View,
    card: Element<'_>,
    features: &[Feature<'_>],
) -> Option<String> {
    let feature_words: HashSet<String> = features
        .iter()
        .map(|feature| collapsed(&format!("{} {}", feature.value, feature.key)))
        .collect();
    let mut queue: std::collections::VecDeque<Element<'_>> = shown_children(reading, card).into();
    while let Some(at) = queue.pop_front() {
        let children = shown_children(reading, at);
        queue.extend(children.iter().copied());
        let words = view
            .words_up_to(reading, at, TITLE_MOST_CHARACTERS)
            .unwrap_or("")
            .to_owned();
        if words.is_empty() {
            continue;
        }
        let line = collapsed(&words);
        if feature_words.contains(&line)
            || features
                .iter()
                .any(|feature| feature.key == line || feature.value == line)
            || !NAMING.is_match(&line)
        {
            continue;
        }
        if children.iter().any(|&child| {
            !view
                .words_up_to(reading, child, TITLE_MOST_CHARACTERS)
                .unwrap_or("")
                .is_empty()
        }) {
            continue;
        }
        return Some(line);
    }
    None
}

/// The distinct words of a text, lower-cased.
fn words_of(text: &str) -> HashSet<String> {
    WORD.find_iter(&text.to_lowercase())
        .map(|word| word.as_str().to_owned())
        .collect()
}

/// Whether a card's name and its features' keys and values hold `CARD_WORDS_WRITTEN_LEAST` of its
/// distinct words.
fn writes_most_of(
    reading: &Reading<'_>,
    item: Element<'_>,
    title: &str,
    features: &[Feature<'_>],
) -> bool {
    let mut written_text = title.to_owned();
    for feature in features {
        written_text.push(' ');
        written_text.push_str(&feature.key);
        written_text.push(' ');
        written_text.push_str(&feature.value);
    }
    let written_words = words_of(&written_text);
    let mut shown: HashSet<String> = HashSet::new();
    let mut left = vec![item];
    while let Some(node) = left.pop() {
        match node.value() {
            Node::Text(words) => {
                if reading.text_shown(node) {
                    // Words never run across two texts: the words of each are the words of all.
                    shown.extend(words_of(&words.text));
                    // Of all it shows, the written words hold at most as many as they are.
                    if share(written_words.len(), shown.len()) < CARD_WORDS_WRITTEN_LEAST {
                        return false;
                    }
                }
            }
            Node::Element(_) if node == item || written(reading, node) => {
                let children: Vec<_> = node.children().collect();
                left.extend(children.into_iter().rev());
            }
            _ => {}
        }
    }
    if shown.is_empty() {
        return false;
    }
    let held = shown
        .iter()
        .filter(|word| written_words.contains(*word))
        .count();
    share(held, shown.len()) >= CARD_WORDS_WRITTEN_LEAST
}

/// The share `held` is of `of`.
fn share(held: usize, of: usize) -> f64 {
    held as f64 / of as f64
}

/// Whether an element shows an image the Markdown writes ([`images::is_written`]) or a link to an
/// address, in it or under it.
fn shows_image_or_link(reading: &Reading<'_>, element: Element<'_>) -> bool {
    let mut left = vec![element];
    while let Some(node) = left.pop() {
        let Some(at) = node.value().as_element() else {
            continue;
        };
        let shows = match html_tag(at) {
            "img" => images::is_written(
                reading,
                at,
                image_written(at, reading.base.as_ref()).as_deref(),
            ),
            "a" => at
                .attr("href")
                .and_then(|href| written_form(href, reading.base.as_ref(), link_address))
                .is_some(),
            _ => false,
        };
        if shows {
            return true;
        }
        left.extend(
            child_elements(node)
                .map(|(child, _)| child)
                .filter(|&child| written(reading, child)),
        );
    }
    false
}

/// Whether an element shows a table or a form under it.
fn holds_table_or_form(reading: &Reading<'_>, element: Element<'_>) -> bool {
    let mut left: Vec<Element<'_>> = child_elements(element).map(|(child, _)| child).collect();
    while let Some(node) = left.pop() {
        if !written(reading, node) {
            continue;
        }
        let at = node.value().as_element().expect("an element");
        if is_table(at) || html_tag(at) == "form" {
            return true;
        }
        left.extend(child_elements(node).map(|(child, _)| child));
    }
    false
}

/// A run of cards as a table: each key a row of the cards' values.
fn table_of(run: Vec<Card<'_>>) -> Run<'_> {
    let rows = run[0]
        .features
        .iter()
        .enumerate()
        .map(|(at, feature)| {
            let mut row = vec![feature.key.clone()];
            row.extend(run.iter().map(|card| {
                card.features
                    .get(at)
                    .map_or_else(String::new, |feature| feature.value.clone())
            }));
            row
        })
        .collect();
    Run {
        items: run.iter().map(|card| card.item).collect(),
        features: run
            .iter()
            .map(|card| {
                card.features
                    .iter()
                    .map(|feature| feature.element)
                    .collect()
            })
            .collect(),
        rows,
    }
}
