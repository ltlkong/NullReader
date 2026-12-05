//! Repeated-item detection (MDR, Liu, Grossman & Zhai 2003, simplified).

pub(crate) mod join;
pub(crate) mod main;

use std::borrow::Cow;

use crate::dom::Dom;
use crate::dom::paths::{PathSets, jaccard};

/// Widest item in sibling nodes.
pub(crate) const MAX_ITEM_WIDTH: usize = 3;

/// Jaccard similarity of tag-path sets at or above which two groups count as rendered from the same
/// template.
pub(crate) const ALIKE_JACCARD: f64 = 0.5;

/// Fewest groups kept as a run before joining.
pub(crate) const MIN_RUN_ITEMS: usize = 2;

/// One repeated item: 1..=3 adjacent sibling elements, as node indices.
pub type Item = Vec<usize>;

/// Alike adjacent groups under one parent.
#[derive(Debug, Clone)]
pub struct Run {
    /// The parent the groups stand under.
    pub parent: usize,
    /// The siblings a group is made of.
    pub width: usize,
    /// The groups.
    pub items: Vec<Item>,
}

/// Whether two groups (with their fingerprints) were rendered from the same template.
pub(crate) fn alike(dom: &Dom<'_>, a: &[usize], b: &[usize], set_a: &[u64], set_b: &[u64]) -> bool {
    // Member by member the tags must match.
    if a.len() != b.len()
        || a.iter()
            .zip(b)
            .any(|(&x, &y)| dom.node(x).tag != dom.node(y).tag)
    {
        return false;
    }
    // Same tags and same class stems is the template saying so outright, even when the content
    // inside differs a lot.
    let same_labels = a
        .iter()
        .zip(b)
        .all(|(&x, &y)| dom.node(x).label == dom.node(y).label);
    if same_labels && a.iter().any(|&x| dom.node(x).classed) {
        return true;
    }
    jaccard(set_a, set_b) >= ALIKE_JACCARD
}

/// Every run in the document, parents in document order.
pub fn find_runs(dom: &Dom<'_>, paths: &PathSets) -> Vec<Run> {
    let mut runs = Vec::new();
    for parent in 0..dom.len() {
        if dom.node(parent).children.len() >= MIN_RUN_ITEMS {
            runs.extend(runs_under(dom, paths, parent));
        }
    }
    runs
}

/// Runs among the children of `parent`.
pub(crate) fn runs_under(dom: &Dom<'_>, paths: &PathSets, parent: usize) -> Vec<Run> {
    let kids = &dom.node(parent).children;
    let n = kids.len();
    // (width, first child, groups)
    let mut proposals: Vec<(usize, usize, usize)> = Vec::new();
    for width in 1..=MAX_ITEM_WIDTH {
        if n < width * MIN_RUN_ITEMS {
            break;
        }
        for offset in 0..width {
            let groups: Vec<&[usize]> = kids[offset..].chunks_exact(width).collect();
            let sets: Vec<Cow<'_, [u64]>> = groups
                .iter()
                .map(|g| {
                    if g.len() == 1 {
                        Cow::Borrowed(paths.get(g[0]))
                    } else {
                        Cow::Owned(paths.union(g))
                    }
                })
                .collect();
            // A wide group whose members are alike among themselves is several narrow items.
            let usable: Vec<bool> = groups
                .iter()
                .map(|g| width == 1 || !homogeneous(dom, paths, g))
                .collect();
            let mut start = 0;
            for j in 1..=groups.len() {
                let continues = j < groups.len()
                    && usable[j - 1]
                    && usable[j]
                    && alike(dom, groups[j - 1], groups[j], &sets[j - 1], &sets[j]);
                if !continues {
                    if j - start >= MIN_RUN_ITEMS {
                        proposals.push((width, offset + start * width, j - start));
                    }
                    start = j;
                }
            }
        }
    }
    proposals.sort_by(|a, b| {
        (b.0 * b.2)
            .cmp(&(a.0 * a.2))
            .then(a.0.cmp(&b.0))
            .then(a.1.cmp(&b.1))
    });
    let mut taken = vec![false; n];
    let mut runs = Vec::new();
    for (width, first, groups) in proposals {
        let range = first..first + width * groups;
        if taken[range.clone()].iter().any(|&t| t) {
            continue;
        }
        taken[range.clone()].iter_mut().for_each(|t| *t = true);
        let items = kids[range].chunks(width).map(<[usize]>::to_vec).collect();
        runs.push(Run {
            parent,
            width,
            items,
        });
    }
    runs.sort_by_key(|r| r.items[0][0]);
    runs
}

fn homogeneous(dom: &Dom<'_>, paths: &PathSets, group: &[usize]) -> bool {
    let first = group[0];
    group[1..]
        .iter()
        .all(|&m| alike(dom, &[first], &[m], paths.get(first), paths.get(m)))
}

#[cfg(test)]
#[path = "../../tests/unit/lists/mod.rs"]
mod tests;
