//! Tag-path sets: the structural fingerprint used to decide whether two sibling subtrees were
//! rendered from the same template.

use crate::dom::Dom;
use crate::dom::hash::{SEED, mix};

/// Levels below an item that its fingerprint looks at.
pub(crate) const PATH_DEPTH: usize = 4;

/// Hashes kept per set.
pub(crate) const MAX_PATHS: usize = 128;

/// Each node's tag-path set.
#[derive(Debug)]
pub struct PathSets {
    sets: Vec<Vec<u64>>,
}

impl PathSets {
    /// The sets of every node of `dom`.
    pub fn compute(dom: &Dom<'_>) -> Self {
        let n = dom.len();
        // hashes[ix][d]: path from the ancestor `d` levels above `ix` down to `ix`.
        let mut hashes: Vec<[u64; PATH_DEPTH + 1]> = Vec::with_capacity(n);
        let mut sets: Vec<Vec<u64>> = vec![Vec::new(); n];
        for ix in 0..n {
            let node = dom.node(ix);
            let label = u64::from(node.label);
            let mut h = [0u64; PATH_DEPTH + 1];
            h[0] = mix(SEED, label);
            sets[ix].push(h[0]);
            if let Some(parent) = node.parent {
                // Parents precede children in preorder, so their hashes exist.
                let mut ancestor = Some(parent);
                for d in 1..=PATH_DEPTH {
                    let Some(a) = ancestor else { break };
                    h[d] = mix(hashes[parent][d - 1], label);
                    sets[a].push(h[d]);
                    ancestor = dom.node(a).parent;
                }
            }
            hashes.push(h);
        }
        for set in &mut sets {
            set.sort_unstable();
            set.dedup();
            set.truncate(MAX_PATHS);
        }
        PathSets { sets }
    }

    /// The set of the node at `ix`.
    pub fn get(&self, ix: usize) -> &[u64] {
        &self.sets[ix]
    }

    /// Fingerprint of an item made of several adjacent siblings.
    pub fn union(&self, ixs: &[usize]) -> Vec<u64> {
        let mut out: Vec<u64> = ixs
            .iter()
            .flat_map(|&ix| self.sets[ix].iter().copied())
            .collect();
        out.sort_unstable();
        out.dedup();
        out.truncate(MAX_PATHS);
        out
    }
}

/// Jaccard similarity of two sorted, deduplicated sets.
pub(crate) fn jaccard(a: &[u64], b: &[u64]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let (mut i, mut j, mut common) = (0, 0, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                common += 1;
                i += 1;
                j += 1;
            }
        }
    }
    common as f64 / (a.len() + b.len() - common) as f64
}

#[cfg(test)]
#[path = "../../tests/unit/dom/paths.rs"]
mod tests;
