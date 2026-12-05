//! Runs of sibling items that each end in a definition list with the same terms, read as one table
//! on the shared grid (read.rs).

use ego_tree::NodeRef;
use scraper::Node;

use super::grid::{Grid, Slot};
use super::read::{Cell, Heads, Read};
use super::view::{View, child_elements, own_words, written};
use crate::read::Reading;
use crate::read::elements::html_tag;

/// The most characters a term's words take to name a column: a plan's name, a size's, a few words.
const TERM_MOST_CHARACTERS: usize = 80;

/// The tags Markdown writes by a form of their own, with a definition list's.
const MARKDOWN_FORMS: [&str; 33] = [
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "b",
    "strong",
    "i",
    "em",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "th",
    "td",
    "sup",
    "sub",
    "p",
    "li",
    "a",
    "img",
    "br",
    "hr",
    "code",
    "pre",
    "blockquote",
    "del",
    "s",
    "dl",
];

type Element<'a> = NodeRef<'a, Node>;

/// A run of items read as a table.
pub(super) struct Run<'a> {
    /// The items, in page order, each a row of the table.
    pub(super) items: Vec<Element<'a>>,
    /// Each item's definition list: its terms and details are the row's cells, none of its first
    /// cell.
    pub(super) lists: Vec<Element<'a>>,
    /// The table on its grid: a header row of the terms, then a row an item.
    pub(super) read: Read<'a>,
}

/// An item ending in a definition list.
struct Listed<'a> {
    item: Element<'a>,
    list: Element<'a>,
    terms: Vec<Element<'a>>,
    /// Each term's details: one `<dd>` or more.
    details: Vec<Vec<Element<'a>>>,
    /// Whether the item holds content outside its list: its row's first cell.
    labelled: bool,
    /// The terms' words, one key for comparing items.
    key: String,
}

/// Whether the element is written by a form of its own.
fn has_markdown_form(element: Element<'_>) -> bool {
    element.value().as_element().is_some_and(|element| {
        let tag = html_tag(element);
        MARKDOWN_FORMS.contains(&tag) || tag == "dt" || tag == "dd"
    })
}

fn tag_of(element: Element<'_>) -> &str {
    element.value().as_element().map_or("", html_tag)
}

/// The child elements the page shows and writes.
fn shown_children<'a>(reading: &Reading<'_>, element: Element<'a>) -> Vec<Element<'a>> {
    child_elements(element)
        .map(|(child, _)| child)
        .filter(|&child| written(reading, child))
        .collect()
}

/// The runs of `parent`'s children read as tables, in page order.
pub(super) fn runs_in<'a>(
    reading: &Reading<'a>,
    view: &mut View,
    parent: Element<'a>,
) -> Vec<Run<'a>> {
    let mut runs = Vec::new();
    let mut run: Vec<Listed<'a>> = Vec::new();
    let end = |run: &mut Vec<Listed<'a>>, runs: &mut Vec<Run<'a>>| {
        if run.len() >= 2 {
            runs.push(table_of(std::mem::take(run)));
        }
        run.clear();
    };
    for node in parent.children() {
        match node.value() {
            Node::Text(text) => {
                if crate::text::holds_words(&text.text) && reading.text_shown(node) {
                    end(&mut run, &mut runs);
                }
            }
            Node::Element(_) => {
                if !written(reading, node) {
                    continue;
                }
                let item = listed(reading, view, node);
                let differs = item
                    .as_ref()
                    .is_some_and(|item| run.first().is_some_and(|first| first.key != item.key));
                if item.is_none() || differs {
                    end(&mut run, &mut runs);
                }
                run.extend(item);
            }
            _ => {}
        }
    }
    end(&mut run, &mut runs);
    runs
}

/// The definition list an item ends in.
fn list_ending_in<'a>(reading: &Reading<'_>, item: Element<'a>) -> Option<Element<'a>> {
    if tag_of(item) != "li" && has_markdown_form(item) {
        return None;
    }
    let mut at = item;
    loop {
        let next = *shown_children(reading, at).last()?;
        let words_after = next.next_siblings().any(|node| {
            matches!(node.value(), Node::Text(text) if crate::text::holds_words(&text.text))
                && reading.text_shown(node)
        });
        if words_after {
            return None;
        }
        if tag_of(next) == "dl" {
            return (lists_in(reading, item) == 1).then_some(next);
        }
        if has_markdown_form(next) {
            return None;
        }
        at = next;
    }
}

/// How many definition lists the page shows under an element.
fn lists_in(reading: &Reading<'_>, element: Element<'_>) -> usize {
    let mut count = 0;
    let mut left = shown_children(reading, element);
    while let Some(node) = left.pop() {
        if tag_of(node) == "dl" {
            count += 1;
        }
        left.extend(shown_children(reading, node));
    }
    count
}

/// Whether an item holds content outside its list.
fn holds_content_outside(
    reading: &Reading<'_>,
    view: &mut View,
    item: Element<'_>,
    list: Element<'_>,
) -> bool {
    let mut at = item;
    while at != list {
        let children = shown_children(reading, at);
        let Some(&next) = children.last() else {
            return false;
        };
        if own_words(reading, at) {
            return true;
        }
        if children
            .iter()
            .any(|&child| child != next && view.holds_content(reading, child))
        {
            return true;
        }
        at = next;
    }
    false
}

/// A definition list's terms (the first of each pair) and each term's details.
fn terms_of<'a>(
    reading: &Reading<'_>,
    view: &mut View,
    list: Element<'a>,
) -> Option<(Vec<Element<'a>>, Vec<Vec<Element<'a>>>)> {
    let groups: Vec<Element<'a>> = shown_children(reading, list)
        .into_iter()
        .filter(|&child| tag_of(child) == "div")
        .collect();
    if own_words(reading, list) || groups.iter().any(|&group| own_words(reading, group)) {
        return None;
    }
    let parts: Vec<Element<'a>> = child_elements(list)
        .flat_map(|(child, _)| {
            if groups.contains(&child) {
                child_elements(child).map(|(part, _)| part).collect()
            } else {
                vec![child]
            }
        })
        .collect();
    let mut terms = Vec::new();
    let mut details: Vec<Vec<Element<'a>>> = Vec::new();
    let mut term_hidden = false;
    for part in parts {
        let tag = tag_of(part);
        if !written(reading, part) {
            if tag == "dt" {
                term_hidden = true;
            }
            continue;
        }
        if tag == "dt" {
            if details.last().is_some_and(Vec::is_empty) {
                return None;
            }
            terms.push(part);
            details.push(Vec::new());
            term_hidden = false;
        } else if tag == "dd" {
            let last = details.last_mut()?;
            if term_hidden {
                return None;
            }
            last.push(part);
        } else if view.holds_content(reading, part) {
            return None;
        }
    }
    details
        .iter()
        .all(|each| !each.is_empty())
        .then_some((terms, details))
}

/// An item as a row: the definition list it ends in naming two terms or more, each in words that
/// fit one line.
fn listed<'a>(reading: &Reading<'_>, view: &mut View, item: Element<'a>) -> Option<Listed<'a>> {
    let list = list_ending_in(reading, item)?;
    let (terms, details) = terms_of(reading, view, list)?;
    if terms.len() < 2 {
        return None;
    }
    let mut words = Vec::with_capacity(terms.len());
    for &term in &terms {
        let word = view
            .words_up_to(reading, term, TERM_MOST_CHARACTERS)
            .unwrap_or("")
            .to_owned();
        if word.is_empty() {
            return None;
        }
        words.push(word);
    }
    let labelled = holds_content_outside(reading, view, item, list);
    Some(Listed {
        item,
        list,
        terms,
        details,
        labelled,
        key: words.join("\n"),
    })
}

/// A run of items as a table.
fn table_of<'a>(run: Vec<Listed<'a>>) -> Run<'a> {
    let labelled = run.iter().any(|each| each.labelled);
    let mut cells: Vec<Cell<'a>> = Vec::new();
    let place = |cells: &mut Vec<Cell<'a>>, cell: Cell<'a>| {
        cells.push(cell);
        Some(Slot {
            cell: cells.len() - 1,
            starts: true,
        })
    };
    let mut header = Vec::new();
    if labelled {
        header.push(None);
    }
    let mut rows = Vec::new();
    for &term in &run[0].terms {
        header.push(place(
            &mut cells,
            Cell {
                elements: vec![term],
                heads: Heads::Column,
            },
        ));
    }
    rows.push(header);
    for each in &run {
        let mut row = Vec::new();
        if labelled {
            row.push(place(
                &mut cells,
                Cell {
                    elements: vec![each.item],
                    heads: Heads::Row,
                },
            ));
        }
        for details in &each.details {
            row.push(place(
                &mut cells,
                Cell {
                    elements: details.clone(),
                    heads: Heads::Nothing,
                },
            ));
        }
        rows.push(row);
    }
    let columns = rows[0].len();
    Run {
        items: run.iter().map(|each| each.item).collect(),
        lists: run.iter().map(|each| each.list).collect(),
        read: Read {
            grid: Grid {
                cells,
                rows,
                columns,
            },
            header_rows: 1,
            header_columns: usize::from(labelled),
        },
    }
}
