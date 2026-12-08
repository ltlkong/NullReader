//! The repeated items of a parsed page and what is counted of them.

use std::collections::HashMap;

use super::texts::{characters, holds, is_unread, join, outermost, read_texts};
use crate::judge::tree::{NodeId, NodeKind, Tree};

/// What an element holds, every text counted, hidden or not.
#[derive(Clone, Copy, Default)]
struct Held {
    /// Read at all: under no raw text, no kept template.
    read: bool,
    characters: usize,
    drawn: bool,
    children: u32,
}

/// What each element under `root` holds, `root` too.
struct Contents {
    root: NodeId,
    held: Vec<Held>,
}

impl Contents {
    fn read(tree: &dyn Tree, root: NodeId, drawn: &[NodeId]) -> Self {
        let end = tree.end(root);
        let mut held = vec![Held::default(); (end - root) as usize];
        let mut n = root;
        while n < end {
            if tree.is_element(n) {
                if n != root && is_unread(tree, n) {
                    n = tree.end(n);
                    continue;
                }
                held[(n - root) as usize] = Held {
                    read: true,
                    characters: 0,
                    drawn: holds(drawn, n),
                    children: 0,
                };
            }
            n += 1;
        }
        for n in (root..end).rev() {
            let Some(parent) = tree.parent(n).filter(|p| *p >= root && n != root) else {
                continue;
            };
            let at = (n - root) as usize;
            let up = (parent - root) as usize;
            match tree.kind(n) {
                NodeKind::Text if held[up].read => held[up].characters += characters(tree.text(n)),
                NodeKind::Element if held[at].read => {
                    held[up].characters += held[at].characters;
                    held[up].drawn |= held[at].drawn;
                    held[up].children += 1;
                }
                _ => {}
            }
        }
        Self { root, held }
    }

    fn of(&self, node: NodeId) -> Option<&Held> {
        self.held
            .get(node.checked_sub(self.root)? as usize)
            .filter(|h| h.read)
    }

    fn holds_nothing(&self, node: NodeId) -> bool {
        self.of(node).is_none_or(|h| h.characters == 0 && !h.drawn)
    }

    fn characters(&self, node: NodeId) -> usize {
        self.of(node).map_or(0, |h| h.characters)
    }

    /// The elements read, in document order.
    fn elements(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.held
            .iter()
            .enumerate()
            .filter(|(_, h)| h.read)
            .map(|(at, _)| self.root + at as u32)
    }
}

fn child_elements(tree: &dyn Tree, parent: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    let mut next = tree.first_child(parent);
    std::iter::from_fn(move || {
        while let Some(n) = next {
            next = tree.next_sibling(n);
            if tree.is_element(n) {
                return Some(n);
            }
        }
        None
    })
}

/// What reading items takes of the page.
pub(super) struct ItemsOf<'a> {
    pub tree: &'a dyn Tree,
    /// The elements drawn with no text, in document order.
    pub drawn: &'a [NodeId],
    /// By node: the markup hides the element (itself, not what is above).
    pub hidden_itself: &'a dyn Fn(NodeId) -> bool,
}

impl ItemsOf<'_> {
    /// The items under `root` by tag and class, and what each element holds.
    fn by_class(&self, root: NodeId) -> (HashMap<String, Vec<NodeId>>, Contents) {
        let tree = self.tree;
        let contents = Contents::read(tree, root, self.drawn);
        let mut by_key: HashMap<String, (usize, Vec<NodeId>)> = HashMap::new();
        for parent in contents.elements() {
            let mut siblings: Vec<(String, Vec<NodeId>)> = Vec::new();
            for child in child_elements(tree, parent) {
                let may_be_item = contents.of(child).is_some_and(|h| h.children > 0)
                    && !(self.hidden_itself)(child);
                if !may_be_item {
                    continue;
                }
                let key = format!(
                    "{} {}",
                    tree.name(child),
                    tree.attr(child, "class").unwrap_or("")
                );
                match siblings.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, alike)) => alike.push(child),
                    None => siblings.push((key, vec![child])),
                }
            }
            for (key, alike) in siblings {
                let found = by_key.entry(key).or_default();
                found.0 += alike.len();
                if alike.len() >= 2 {
                    found.1.extend(alike);
                }
            }
        }
        let groups = by_key
            .into_iter()
            .filter(|(_, (carrying, items))| items.len() * 2 >= *carrying && !items.is_empty())
            .map(|(key, (_, items))| (key, items))
            .collect();
        (groups, contents)
    }

    /// The most text a list under `roots` lacks.
    pub(super) fn unfilled_text(&self, roots: &[NodeId], empty_per_filled: f64) -> f64 {
        #[derive(Default)]
        struct Counted {
            empty: usize,
            filled: usize,
            filled_characters: usize,
        }
        let mut by_class: HashMap<String, Counted> = HashMap::new();
        for root in outermost(self.tree, roots) {
            let (groups, contents) = self.by_class(root);
            for (key, items) in groups {
                let counted = by_class.entry(key).or_default();
                for item in items {
                    if contents.holds_nothing(item) {
                        counted.empty += 1;
                    } else {
                        counted.filled += 1;
                        counted.filled_characters += contents.characters(item);
                    }
                }
            }
        }
        by_class
            .values()
            .filter(|c| c.filled > 0 && c.empty as f64 >= empty_per_filled * c.filled as f64)
            .map(|c| (c.empty * c.filled_characters) as f64 / c.filled as f64)
            .fold(0.0, f64::max)
    }

    /// The elements that hold one of `nodes`: every element above each.
    fn holders(&self, nodes: impl Iterator<Item = NodeId>) -> Vec<bool> {
        let mut holding = vec![false; self.tree.len()];
        for node in nodes {
            let mut up = self.tree.parent(node);
            while let Some(n) = up {
                if std::mem::replace(&mut holding[n as usize], true) {
                    break;
                }
                up = self.tree.parent(n);
            }
        }
        holding
    }

    /// Whether an item shows something loading.
    fn is_loading(&self, item: NodeId, root: NodeId, loaders: &[NodeId], holding: &[bool]) -> bool {
        if !holding[item as usize] {
            return false;
        }
        let mut up = Some(item);
        while let Some(n) = up.filter(|n| *n != root) {
            if holds(loaders, n) {
                return false;
            }
            up = self.tree.parent(n);
        }
        true
    }

    /// The most items of one list under `roots` that are empty but for one of `loaders`, of the
    /// groups with at least `loading_per_filled` such items for each filled one.
    pub(super) fn loading_items(
        &self,
        roots: &[NodeId],
        loaders: &[NodeId],
        loading_per_filled: f64,
    ) -> f64 {
        let holding = self.holders(loaders.iter().copied());
        let mut by_class: HashMap<String, (usize, usize)> = HashMap::new();
        for root in outermost(self.tree, roots) {
            let (groups, contents) = self.by_class(root);
            for (key, items) in groups {
                let (loading, filled) = by_class.entry(key).or_default();
                for item in items {
                    if !contents.holds_nothing(item) {
                        *filled += 1;
                    } else if self.is_loading(item, root, loaders, &holding) {
                        *loading += 1;
                    }
                }
            }
        }
        by_class
            .values()
            .filter(|(loading, filled)| *loading as f64 >= loading_per_filled * *filled as f64)
            .map(|(loading, _)| *loading as f64)
            .fold(0.0, f64::max)
    }

    /// Whether a placeholder under `root` stands for text.
    fn stands_for_text(&self, placeholder: NodeId, root: NodeId, contents: &Contents) -> bool {
        let mut up = self.tree.parent(placeholder);
        while let Some(n) = up {
            let Some(held) = contents.of(n) else {
                return false;
            };
            if held.drawn {
                return false;
            }
            if held.characters > 0 {
                return true;
            }
            if n == root {
                return false;
            }
            up = self.tree.parent(n);
        }
        false
    }

    /// The most items of one list under `roots`, none of `loaders` nor in one, that hold text and
    /// one of `placeholders` standing for text.
    pub(super) fn partly_loading_items(
        &self,
        roots: &[NodeId],
        loaders: &[NodeId],
        placeholders: &[NodeId],
    ) -> f64 {
        let mut by_class: HashMap<String, usize> = HashMap::new();
        for root in outermost(self.tree, roots) {
            let (groups, contents) = self.by_class(root);
            let holding =
                self.holders(placeholders.iter().copied().filter(|p| {
                    self.tree.is_element(*p) && self.stands_for_text(*p, root, &contents)
                }));
            for (key, items) in groups {
                let loading = by_class.entry(key).or_default();
                for item in items {
                    if contents.characters(item) > 0
                        && self.is_loading(item, root, loaders, &holding)
                    {
                        *loading += 1;
                    }
                }
            }
        }
        by_class.values().copied().max().unwrap_or(0) as f64
    }

    /// The most items of one list under `roots` that are copies of one placeholder: each is or
    /// holds one of `named`, and all hold one same text, not empty.
    pub(super) fn copied_items(&self, roots: &[NodeId], named: &[NodeId]) -> f64 {
        let holding = self.holders(named.iter().copied());
        let mut copies: HashMap<(String, String), usize> = HashMap::new();
        for root in outermost(self.tree, roots) {
            let (groups, contents) = self.by_class(root);
            for (key, items) in groups {
                for item in items {
                    if contents.characters(item) == 0
                        || !(holds(named, item) || holding[item as usize])
                    {
                        continue;
                    }
                    let text = join(self.tree, &read_texts(self.tree, &[item]));
                    *copies.entry((key.clone(), text)).or_default() += 1;
                }
            }
        }
        copies.values().copied().max().unwrap_or(0) as f64
    }

    /// The most placeholders one element under `roots` holds as its only children, the element
    /// holding nothing.
    pub(super) fn placeholder_rows(&self, roots: &[NodeId], placeholders: &[NodeId]) -> f64 {
        let mut most = 0;
        for root in outermost(self.tree, roots) {
            let contents = Contents::read(self.tree, root, self.drawn);
            let mut parents: Vec<NodeId> = placeholders
                .iter()
                .filter_map(|p| self.tree.parent(*p))
                .filter(|parent| contents.of(*parent).is_some() && contents.holds_nothing(*parent))
                .collect();
            parents.sort_unstable();
            parents.dedup();
            for parent in parents {
                let rows: Vec<NodeId> = child_elements(self.tree, parent)
                    .filter(|c| contents.of(*c).is_some())
                    .collect();
                if rows.iter().all(|row| holds(placeholders, *row)) {
                    most = most.max(rows.len());
                }
            }
        }
        most as f64
    }
}
