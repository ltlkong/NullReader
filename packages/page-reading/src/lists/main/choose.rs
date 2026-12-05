//! Choosing which candidate lists a page holds.

use crate::dom::Dom;
use crate::lists::join::{ItemList, item_text};

/// Items a list needs: two alike siblings are a coincidence as often as a template.
pub(crate) const MIN_ITEMS: usize = 3;

/// Share of the heaviest list's weight another item list needs to be chosen.
pub(crate) const SECONDARY_WEIGHT_SHARE: f64 = 0.5;

/// Most lists chosen per page.
pub(crate) const MAX_LISTS: usize = 20;

/// What a candidate list is: a list of repeated items, or a data table as the caller reads it
/// (`T`).
#[derive(Debug)]
pub enum Source<T> {
    /// Repeated items.
    Items(ItemList),
    /// A data table.
    Table(T),
}

/// A list the page may hold, weighed.
#[derive(Debug)]
pub struct Candidate<T> {
    /// What the list is.
    pub source: Source<T>,
    /// Items x median item text (at least 1, so textless galleries rank).
    pub weight: f64,
    /// Its items, or its table's rows.
    pub count: usize,
    /// Subtree ranges of the items (of the table for tables), sorted.
    ranges: Vec<(usize, usize)>,
}

impl<T> Candidate<T> {
    /// A list of repeated items, weighed.
    pub fn items(dom: &Dom<'_>, list: ItemList) -> Self {
        let texts: Vec<usize> = list.items.iter().map(|i| item_text(dom, i)).collect();
        let mut ranges: Vec<(usize, usize)> = list
            .items
            .iter()
            .flatten()
            .map(|&ix| (ix, dom.node(ix).end))
            .collect();
        ranges.sort_unstable();
        Candidate {
            weight: weight(texts),
            count: list.items.len(),
            ranges,
            source: Source::Items(list),
        }
    }

    /// The data table at node `table`, weighed by the visible text of each of its rows
    /// (`row_texts`).
    pub fn table(dom: &Dom<'_>, table: usize, row_texts: Vec<usize>, read: T) -> Self {
        let count = row_texts.len();
        Candidate {
            weight: weight(row_texts),
            count,
            ranges: vec![(table, dom.node(table).end)],
            source: Source::Table(read),
        }
    }

    fn overlaps(&self, other: &Candidate<T>) -> bool {
        // Subtrees are nested or disjoint; a sorted sweep finds any overlap.
        let (mut i, mut j) = (0, 0);
        while i < self.ranges.len() && j < other.ranges.len() {
            let (a, b) = (self.ranges[i], other.ranges[j]);
            if a.0 < b.1 && b.0 < a.1 {
                return true;
            }
            if a.1 <= b.0 { i += 1 } else { j += 1 }
        }
        false
    }
}

/// Number of items times their median text length.
pub(crate) fn weight(mut texts: Vec<usize>) -> f64 {
    if texts.is_empty() {
        return 0.0;
    }
    texts.sort_unstable();
    texts.len() as f64 * texts[texts.len() / 2].max(1) as f64
}

/// The lists the page holds, heaviest first.
pub fn choose<T>(mut candidates: Vec<Candidate<T>>) -> Vec<Candidate<T>> {
    candidates.sort_by(|a, b| b.weight.total_cmp(&a.weight).then(b.count.cmp(&a.count)));
    let heaviest = candidates.first().map_or(0.0, |c| c.weight);
    let mut chosen: Vec<Candidate<T>> = Vec::new();
    for c in candidates {
        if chosen.len() >= MAX_LISTS {
            break;
        }
        let is_table = matches!(c.source, Source::Table(_));
        if !is_table && c.weight < SECONDARY_WEIGHT_SHARE * heaviest {
            continue;
        }
        if chosen.iter().any(|k| k.overlaps(&c)) {
            continue;
        }
        chosen.push(c);
    }
    chosen
}

#[cfg(test)]
#[path = "../../../tests/unit/lists/main/choose.rs"]
mod tests;
