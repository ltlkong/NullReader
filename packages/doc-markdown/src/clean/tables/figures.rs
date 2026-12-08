//! Sibling items that each show a label over a figure, written as one table under an empty header,
//! one row per item.

use std::sync::LazyLock;

use ego_tree::NodeRef;
use regex::Regex;
use scraper::Node;

use super::view::{View, written};
use crate::address::{link_address, written_form};
use crate::read::Reading;
use crate::read::elements::html_tag;
use crate::text::holds_words;

type Element<'a> = NodeRef<'a, Node>;

/// The most characters of an item's label: a name, not a sentence.
const LABEL_MOST_CHARACTERS: usize = 60;

/// The most characters of an item's value: a figure or two (`24.24% 3.06%`).
const VALUE_MOST_CHARACTERS: usize = 30;

/// The fewest items a run takes to be written as a table.
const LEAST_ITEMS: usize = 2;

/// The parents whose children are no items of their own.
const NOT_ITEM_PARENTS: [&str; 8] = ["ul", "ol", "menu", "dl", "table", "thead", "tbody", "tr"];

/// A word of a figure: a number with what sits on it, a clock's time (`00:09:59`), or a comparison
/// before one (`>` of `> 10001`).
static FIGURE_WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[<>≈~]|[#$€£¥₹+\-−±]*\p{Nd}[\p{Nd},.]*(?:%|[KMBTkmb]|x)?|\p{Nd}{1,2}(?::\p{Nd}{2}){1,2})$")
        .expect("a pattern")
});

/// A letter: what a label holds, and a figure's words do not but for a magnitude.
static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}").expect("a pattern"));

/// A digit: what a figure holds one of at least.
static DIGIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Nd}").expect("a pattern"));

/// An item read as a row of a figure table.
pub(super) struct Item<'a> {
    pub(super) item: Element<'a>,
    /// The element showing the label.
    pub(super) label: Element<'a>,
    /// The elements showing the value: its figure, and a line after it (`#1`, then `United
    /// States`).
    pub(super) value: Vec<Element<'a>>,
    /// The address of the link the item is, or the one its label and value stand in (a referral's
    /// row).
    pub(super) href: Option<String>,
}

/// A run of items written as one table.
pub(super) struct Run<'a> {
    pub(super) items: Vec<Item<'a>>,
}

/// Whether a text is a figure: words of figures alone (`FIGURE_WORD`), one at least that holds a
/// digit.
fn is_figure(text: &str) -> bool {
    text.split_whitespace()
        .all(|word| FIGURE_WORD.is_match(word))
        && text.split_whitespace().any(|word| DIGIT.is_match(word))
}

/// The shown child elements that show words, in page order; none where words stand between them.
fn worded_children<'a>(
    reading: &Reading<'a>,
    view: &mut View,
    element: Element<'a>,
) -> Option<Vec<Element<'a>>> {
    let mut children = Vec::new();
    for node in element.children() {
        match node.value() {
            Node::Text(text) if holds_words(&text.text) && reading.text_shown(node) => return None,
            Node::Element(_)
                if written(reading, node)
                    && view.words_up_to(reading, node, LABEL_MOST_CHARACTERS) != Some("") =>
            {
                children.push(node);
            }
            _ => {}
        }
    }
    Some(children)
}

/// The parts an item shows its words in.
fn parts_of<'a>(
    reading: &Reading<'a>,
    view: &mut View,
    item: Element<'a>,
) -> Option<(Vec<Element<'a>>, Option<Element<'a>>)> {
    let mut link = None;
    let mut at = item;
    loop {
        if at
            .value()
            .as_element()
            .is_some_and(|element| html_tag(element) == "a")
        {
            link.get_or_insert(at);
        }
        let children = worded_children(reading, view, at)?;
        match children.as_slice() {
            [] => return None,
            [only] => at = *only,
            _ => return Some((children, link)),
        }
    }
}

/// Whether two elements stand in one line.
fn in_one_line(reading: &Reading<'_>, first: Element<'_>, second: Element<'_>) -> bool {
    let inline = |node: Element<'_>| reading.facts(node).is_some_and(|facts| facts.inline);
    inline(first) && inline(second)
}

/// An item as a figure item: two or three parts, a label, a figure under it (not in its line) and a
/// line after it.
fn item_of<'a>(reading: &Reading<'a>, view: &mut View, item: Element<'a>) -> Option<Item<'a>> {
    let (parts, link) = parts_of(reading, view, item)?;
    let (&label, &figure, after) = match parts.as_slice() {
        [label, figure] => (label, figure, None),
        [label, figure, after] => (label, figure, Some(*after)),
        _ => return None,
    };
    let tag = label.value().as_element().map(html_tag);
    if matches!(tag, Some("h1" | "h2" | "h3" | "h4" | "h5" | "h6"))
        || in_one_line(reading, label, figure)
    {
        return None;
    }
    let label_words = view.words_up_to(reading, label, LABEL_MOST_CHARACTERS)?;
    if !LETTER.is_match(label_words) || is_figure(label_words) {
        return None;
    }
    if !is_figure(view.words_up_to(reading, figure, VALUE_MOST_CHARACTERS)?) {
        return None;
    }
    if let Some(after) = after {
        view.words_up_to(reading, after, LABEL_MOST_CHARACTERS)?;
    }
    let href = link
        .and_then(|link| link.value().as_element()?.attr("href"))
        .and_then(|href| written_form(href, reading.base.as_ref(), link_address));
    Some(Item {
        item,
        label,
        value: std::iter::once(figure).chain(after).collect(),
        href,
    })
}

/// The runs of `parent`'s children read as figure tables, in page order.
pub(super) fn runs_in<'a>(
    reading: &Reading<'a>,
    view: &mut View,
    parent: Element<'a>,
) -> Vec<Run<'a>> {
    if parent
        .value()
        .as_element()
        .is_some_and(|element| NOT_ITEM_PARENTS.contains(&html_tag(element)))
    {
        return Vec::new();
    }
    let mut runs = Vec::new();
    let mut run: Vec<Item<'a>> = Vec::new();
    let end = |run: &mut Vec<Item<'a>>, runs: &mut Vec<Run<'a>>| {
        if run.len() >= LEAST_ITEMS {
            runs.push(Run {
                items: std::mem::take(run),
            });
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
            Node::Element(_) => {
                if !written(reading, node) {
                    continue;
                }
                match item_of(reading, view, node) {
                    Some(item) => run.push(item),
                    None => end(&mut run, &mut runs),
                }
            }
            _ => {}
        }
    }
    end(&mut run, &mut runs);
    runs
}
