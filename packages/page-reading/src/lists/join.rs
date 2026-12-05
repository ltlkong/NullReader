//! Joining runs that are pieces of one list.

use std::collections::HashMap;

use super::{Item, Run, alike};
use crate::dom::Dom;
use crate::dom::paths::PathSets;

/// How far above each run's parent the common ancestor of two pieces may be.
pub(crate) const MAX_JOIN_LEVELS: usize = 3;

/// Later runs (in document order) each run is compared with for joining.
pub(crate) const JOIN_WINDOW: usize = 8;

/// Share of a wrapper's text its piece must carry.
pub(crate) const WRAPPER_TEXT_SHARE: f64 = 0.8;

/// Elements an item needs (median over the run) to count as a record rather than a single formatted
/// value.
pub(crate) const MIN_RECORD_NODES: usize = 3;

/// Share of a list's items that must be wrappers of finer lists for the list to count as layout
/// rather than records.
pub(crate) const WRAPPER_ITEM_SHARE: f64 = 0.8;

/// A candidate list: one run, or several joined runs.
#[derive(Debug, Clone)]
pub struct ItemList {
    /// Lowest common ancestor of the pieces' parents.
    pub container: usize,
    /// The items, in document order.
    pub items: Vec<Item>,
    /// Parents of the joined runs.
    pub parents: Vec<usize>,
}

/// Visible text in an item.
pub(crate) fn item_text(dom: &Dom<'_>, item: &[usize]) -> usize {
    item.iter().map(|&ix| dom.node(ix).text_len).sum()
}

/// Elements in an item, all members' subtrees included.
pub(crate) fn item_nodes(dom: &Dom<'_>, item: &[usize]) -> usize {
    item.iter().map(|&ix| dom.node(ix).end - ix).sum()
}

/// Whether a run's items look like records (see [`MIN_RECORD_NODES`]).
pub(crate) fn is_substantial(dom: &Dom<'_>, items: &[Item]) -> bool {
    let mut sizes: Vec<usize> = items.iter().map(|i| item_nodes(dom, i)).collect();
    sizes.sort_unstable();
    sizes[sizes.len() / 2] >= MIN_RECORD_NODES
}

fn run_text(dom: &Dom<'_>, run: &Run) -> usize {
    run.items.iter().map(|i| item_text(dom, i)).sum()
}

/// Share of `ancestor`'s text carried by `run` (1 for textless ancestors, e.g. image galleries).
fn share(dom: &Dom<'_>, run: &Run, ancestor: usize) -> f64 {
    let total = dom.node(ancestor).text_len;
    if total == 0 {
        1.0
    } else {
        run_text(dom, run) as f64 / total as f64
    }
}

/// Group `runs` into candidate lists.
pub fn join(dom: &Dom<'_>, paths: &PathSets, mut runs: Vec<Run>) -> Vec<ItemList> {
    runs.sort_by_key(|r| r.items[0][0]);
    let starts: Vec<usize> = runs.iter().map(|r| r.items[0][0]).collect();
    let ends: Vec<usize> = runs
        .iter()
        .map(|r| {
            r.items
                .iter()
                .flatten()
                .map(|&ix| dom.node(ix).end)
                .max()
                .unwrap_or(0)
        })
        .collect();
    let substantial: Vec<bool> = runs.iter().map(|r| is_substantial(dom, &r.items)).collect();
    let first_sets: Vec<Vec<u64>> = runs.iter().map(|r| paths.union(&r.items[0])).collect();

    let mut uf = UnionFind::new(runs.len());
    for i in 0..runs.len() {
        if !substantial[i] {
            continue;
        }
        // Runs nested inside run i's items start before it ends: skip them.
        let from = starts.partition_point(|&s| s < ends[i]);
        for j in from..(from + JOIN_WINDOW).min(runs.len()) {
            if substantial[j] && joinable(dom, &runs[i], &runs[j], &first_sets[i], &first_sets[j]) {
                uf.union(i, j);
            }
        }
    }

    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..runs.len() {
        groups.entry(uf.find(i)).or_default().push(i);
    }
    let mut lists: Vec<ItemList> = groups
        .into_values()
        .map(|members| {
            let parents: Vec<usize> = members.iter().map(|&m| runs[m].parent).collect();
            let container = parents
                .iter()
                .copied()
                .reduce(|a, b| dom.lca(a, b))
                .unwrap_or(parents[0]);
            let items = members
                .iter()
                .flat_map(|&m| runs[m].items.iter().cloned())
                .collect();
            ItemList {
                container,
                items,
                parents,
            }
        })
        .collect();
    lists.sort_by_key(|l| l.items[0][0]);
    lists
}

fn joinable(dom: &Dom<'_>, a: &Run, b: &Run, set_a: &[u64], set_b: &[u64]) -> bool {
    if a.width != b.width || a.parent == b.parent {
        return false;
    }
    let top = dom.lca(a.parent, b.parent);
    if top == a.parent || top == b.parent {
        return false;
    }
    let (depth_top, depth_a, depth_b) = (
        dom.node(top).depth,
        dom.node(a.parent).depth,
        dom.node(b.parent).depth,
    );
    if depth_a - depth_top > MAX_JOIN_LEVELS || depth_b - depth_top > MAX_JOIN_LEVELS {
        return false;
    }
    // Each piece must be (nearly) all of its branch: wrappers, not records.
    let (branch_a, branch_b) = (
        dom.branch_below(top, a.parent),
        dom.branch_below(top, b.parent),
    );
    if share(dom, a, branch_a) < WRAPPER_TEXT_SHARE || share(dom, b, branch_b) < WRAPPER_TEXT_SHARE
    {
        return false;
    }
    alike(dom, &a.items[0], &b.items[0], set_a, set_b)
}

/// Nodes that are mere wrappers of a finer list.
pub(crate) fn wrappers(dom: &Dom<'_>, runs: &[Run]) -> Vec<bool> {
    let mut out = vec![false; dom.len()];
    for run in runs.iter().filter(|r| is_substantial(dom, &r.items)) {
        for a in dom.ancestors(run.parent).take(MAX_JOIN_LEVELS + 1) {
            if share(dom, run, a) >= WRAPPER_TEXT_SHARE {
                out[a] = true;
            }
        }
    }
    out
}

/// Whether most items of `list` only wrap finer lists.
pub(crate) fn is_wrapper_list(list: &ItemList, wrappers: &[bool]) -> bool {
    let wrapped = list
        .items
        .iter()
        .filter(|item| item.iter().any(|&ix| wrappers[ix]))
        .count();
    wrapped as f64 >= WRAPPER_ITEM_SHARE * list.items.len() as f64
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        UnionFind {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            // Keep the earlier run as root so groups stay in document order.
            self.parent[ra.max(rb)] = ra.min(rb);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/lists/join.rs"]
mod tests;
