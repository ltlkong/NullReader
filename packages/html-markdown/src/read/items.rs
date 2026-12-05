//! A page's repeated items found from markup alone.

use std::collections::HashSet;

use ego_tree::{NodeId, NodeRef};
use scraper::Node;
use scraper::node::Element;

use super::elements::{html_tag, never_shown};
use super::{IdMap, IdSet, Reading, State};

/// How deep under an item its tag paths are compared: deep enough for a card's own fields.
const MAX_DEPTH: usize = 4;

/// The most siblings that repeat together as one item: a story of Hacker
/// News is three rows.
const MAX_GROUP_WIDTH: usize = 3;

/// How alike two groups' tag paths must be (Jaccard) to be items of one list.
const SIMILAR: f64 = 0.5;

/// How many times more of a parent's children a grouping of wider items is to put into runs than a
/// narrower one to be taken.
const WIDER_GAIN: f64 = 1.5;

/// Levels within which the parents of two runs of one list meet.
const NEAR_LEVELS: usize = 3;

/// The fewest items with text a page's main list has: two alike blocks are a pair, not yet a list.
pub(crate) const MAIN_LIST_ITEMS: usize = 3;

/// The fewest items of a list inside an item of the same kind.
const NESTED_LIST_ITEMS: usize = 2;

/// The share of the weightiest list's weight another list has to be a main list too.
const MAIN_LIST_SHARE: f64 = 0.5;

/// A card list: the place of the item each of its elements is part of, and how many items that are
/// cards it takes to be written as a list.
pub(crate) struct CardList {
    pub(crate) items: IdMap<usize>,
    pub(crate) least: usize,
}

/// The page's card lists, by the parent their items are children of.
pub(crate) type CardLists = IdMap<CardList>;

/// What an element holds: the characters of its texts (each trimmed), and whether it holds
/// something drawn.
#[derive(Clone, Copy, Default)]
struct Contents {
    characters: usize,
    drawn: bool,
}

/// A group of siblings as compared.
#[derive(Clone)]
struct Shape {
    /// The paths in order, each once.
    paths: Vec<u64>,
    class_key: Option<u64>,
}

/// One item: its sibling elements, in order.
type Item = Vec<NodeId>;

/// A run of alike groups under one parent.
struct Run {
    parent: NodeId,
    width: usize,
    items: Vec<Item>,
    shape: Shape,
}

/// A list being joined from runs, with what a further run is matched against.
struct Joined {
    parent: NodeId,
    width: usize,
    items: Vec<Item>,
    shape: Shape,
    near: IdSet,
    holder: Option<NodeId>,
}

/// A list found: its items in page order and its weight.
struct Found {
    parent: NodeId,
    items: Vec<Item>,
    weight: usize,
}

/// The page as the finder reads it.
struct Finder<'r, 'a> {
    reading: &'r Reading<'a>,
    /// What each element read holds.
    contents: IdMap<Contents>,
    /// The parent of each element read.
    parents: IdMap<NodeId>,
    /// Each element read's place in page order.
    order: IdMap<usize>,
    /// The tag paths under each element, once read.
    paths: IdMap<Vec<u64>>,
}

/// The page's card lists.
pub(crate) fn card_lists<'a>(
    reading: &Reading<'a>,
    holds_code: &dyn Fn(NodeRef<'a, Node>) -> bool,
) -> CardLists {
    let root = reading.html.tree.root();
    let body = root
        .descendants()
        .find(|node| {
            node.value()
                .as_element()
                .is_some_and(|element| html_tag(element) == "body")
        })
        .unwrap_or(root);
    let mut finder = Finder {
        reading,
        contents: IdMap::default(),
        parents: IdMap::default(),
        order: IdMap::default(),
        paths: IdMap::default(),
    };
    let parents = finder.read(body, holds_code);
    let lists = finder.lists(&parents);
    // A notice's list or the frame's is none of the page's.
    let lists: Vec<Found> = lists
        .into_iter()
        .filter(|list| !finder.is_left_out(list.parent))
        .collect();
    let main = finder.main_lists(&lists);
    let nested = finder.same_kind_lists_inside(&lists, &main);
    let mut cards = CardLists::default();
    let chosen = main
        .iter()
        .map(|&at| (at, MAIN_LIST_ITEMS))
        .chain(nested.iter().map(|&at| (at, NESTED_LIST_ITEMS)));
    for (at, least) in chosen {
        let list = &lists[at];
        let tree = &reading.html.tree;
        let Some(parent) = tree.get(list.parent) else {
            continue;
        };
        if is_in_written_list_or_table(parent) {
            continue;
        }
        let alone = list.items.iter().flatten().all(|&id| {
            tree.get(id).is_some_and(|element| {
                element.parent().map(|parent| parent.id()) == Some(list.parent)
                    && element
                        .value()
                        .as_element()
                        .is_some_and(|element| html_tag(element) != "li")
            })
        });
        if !alone {
            continue;
        }
        let items = list
            .items
            .iter()
            .enumerate()
            .flat_map(|(place, item)| item.iter().map(move |&id| (id, place)))
            .collect();
        cards.insert(list.parent, CardList { items, least });
    }
    let mut holding: IdSet = main
        .iter()
        .chain(&nested)
        .flat_map(|&at| lists[at].items.iter().flatten().copied())
        .collect();
    let in_lists: IdSet = lists
        .iter()
        .flat_map(|list| list.items.iter().flatten().copied())
        .collect();
    for reply in finder.lone_replies(&parents, &mut holding, &in_lists) {
        let Some(&parent) = finder.parents.get(&reply) else {
            continue;
        };
        let tree = &reading.html.tree;
        if cards.contains_key(&parent)
            || finder.is_left_out(parent)
            || tree.get(parent).is_none_or(is_in_written_list_or_table)
        {
            continue;
        }
        let mut items = IdMap::default();
        items.insert(reply, 0);
        cards.insert(parent, CardList { items, least: 1 });
    }
    cards
}

/// Whether a parent's children are written by HTML's own form already.
fn is_in_written_list_or_table(parent: NodeRef<'_, Node>) -> bool {
    let tag = parent.value().as_element().map_or("", html_tag);
    matches!(tag, "ul" | "ol" | "menu" | "dl" | "dt" | "dd")
        || std::iter::once(parent)
            .chain(parent.ancestors())
            .any(|node| {
                node.value()
                    .as_element()
                    .is_some_and(|element| html_tag(element) == "table")
            })
}

impl<'a> Finder<'_, 'a> {
    /// The elements under `root` read: what each holds, its parent and its place in page order.
    fn read(
        &mut self,
        root: NodeRef<'a, Node>,
        holds_code: &dyn Fn(NodeRef<'a, Node>) -> bool,
    ) -> Vec<NodeId> {
        let mut parents = Vec::new();
        let mut left = vec![root];
        while let Some(parent) = left.pop() {
            self.order.insert(parent.id(), parents.len());
            parents.push(parent.id());
            if holds_code(parent) {
                continue;
            }
            let at = left.len();
            for child in parent.children() {
                if child.value().is_element() && self.reading.shown(child) {
                    self.parents.insert(child.id(), parent.id());
                    left.push(child);
                }
            }
            left[at..].reverse();
        }
        self.read_contents(root);
        parents
    }

    /// What each element read holds, from the leaves up.
    fn read_contents(&mut self, root: NodeRef<'a, Node>) {
        let mut all: IdMap<Contents> = IdMap::default();
        let mut left = vec![(root, false)];
        while let Some((node, entered)) = left.pop() {
            let Some(element) = node.value().as_element() else {
                continue;
            };
            if !entered {
                left.push((node, true));
                for child in node.children() {
                    if child
                        .value()
                        .as_element()
                        .is_some_and(|child| !never_shown(child))
                    {
                        left.push((child, false));
                    }
                }
                continue;
            }
            let mut own = Contents {
                characters: 0,
                drawn: is_drawn(element),
            };
            for child in node.children() {
                match child.value() {
                    Node::Text(text) => own.characters += text.text.trim().chars().count(),
                    Node::Element(inner) if never_shown(inner) => own.drawn |= is_drawn(inner),
                    Node::Element(_) => {
                        if let Some(below) = all.get(&child.id()) {
                            own.characters += below.characters;
                            own.drawn |= below.drawn;
                        }
                    }
                    _ => {}
                }
            }
            all.insert(node.id(), own);
        }
        all.retain(|id, _| self.parents.contains_key(id));
        self.contents = all;
    }

    fn is_read(&self, id: NodeId) -> bool {
        self.contents.contains_key(&id)
    }

    fn node(&self, id: NodeId) -> NodeRef<'a, Node> {
        self.reading.html.tree.get(id).expect("a node of the page")
    }

    /// The children of a parent that are read.
    fn read_children(&self, parent: NodeId) -> Vec<NodeId> {
        self.node(parent)
            .children()
            .map(|child| child.id())
            .filter(|&child| self.is_read(child))
            .collect()
    }

    /// Whether an element holds nothing a reader sees: no character of text and nothing drawn.
    fn holds_nothing(&self, id: NodeId) -> bool {
        self.contents
            .get(&id)
            .is_some_and(|held| held.characters == 0 && !held.drawn)
    }

    /// The tag paths under an element, `MAX_DEPTH` deep, its own tag first, each hashed.
    fn tag_paths(&mut self, id: NodeId) -> &[u64] {
        if !self.paths.contains_key(&id) {
            let paths = self.read_tag_paths(id);
            self.paths.insert(id, paths);
        }
        &self.paths[&id]
    }

    fn read_tag_paths(&self, id: NodeId) -> Vec<u64> {
        let mut paths = Vec::new();
        let mut left = vec![(id, hash_word(FNV_START, tag_of(self.node(id))), 0)];
        while let Some((at, path, depth)) = left.pop() {
            paths.push(path);
            if depth < MAX_DEPTH {
                for child in self.read_children(at) {
                    let tag = tag_of(self.node(child));
                    left.push((child, hash_word(hash_word(path, "/"), tag), depth + 1));
                }
            }
        }
        paths
    }

    /// The shape of a group of siblings.
    fn shape_of(&mut self, group: &[NodeId]) -> Shape {
        let mut paths = Vec::new();
        for (at, &element) in group.iter().enumerate() {
            for &path in self.tag_paths(element) {
                paths.push(hash_word(path ^ at as u64, ":"));
            }
        }
        paths.sort_unstable();
        paths.dedup();
        let class_key = match group {
            [only] => {
                let node = self.node(*only);
                let element = node.value().as_element().expect("an element");
                element
                    .attr("class")
                    .map(str::trim)
                    .filter(|classes| !classes.is_empty())
                    .map(|classes| hash_word(hash_word(FNV_START, html_tag(element)), classes))
            }
            _ => None,
        };
        Shape { paths, class_key }
    }

    /// Whether a group may be an item: not all running text, and something in it has elements of
    /// its own.
    fn may_be_item(&self, group: &[NodeId]) -> bool {
        if group
            .iter()
            .all(|&id| is_running_text(tag_of(self.node(id))))
        {
            return false;
        }
        group.iter().any(|&id| {
            self.node(id)
                .children()
                .any(|child| self.is_read(child.id()))
        })
    }

    /// The runs among `children` grouped `width` at a time from `start`.
    fn runs_at(
        &mut self,
        parent: NodeId,
        children: &[NodeId],
        width: usize,
        start: usize,
    ) -> Vec<Run> {
        let mut runs = Vec::new();
        let mut run: Vec<(Item, Shape)> = Vec::new();
        let flush = |run: &mut Vec<(Item, Shape)>, runs: &mut Vec<Run>| {
            if run.len() >= 2 {
                let mut paths: Vec<u64> = run
                    .iter()
                    .flat_map(|(_, shape)| shape.paths.iter().copied())
                    .collect();
                paths.sort_unstable();
                paths.dedup();
                let first = run[0].1.class_key;
                let class_key = if run.iter().all(|(_, shape)| shape.class_key == first) {
                    first
                } else {
                    None
                };
                runs.push(Run {
                    parent,
                    width,
                    items: run.drain(..).map(|(item, _)| item).collect(),
                    shape: Shape { paths, class_key },
                });
            }
            run.clear();
        };
        let mut at = start;
        while at + width <= children.len() {
            let group = &children[at..at + width];
            at += width;
            if !self.may_be_item(group) {
                flush(&mut run, &mut runs);
                continue;
            }
            let shape = self.shape_of(group);
            if run
                .last()
                .is_some_and(|(_, last)| likeness(last, &shape) < SIMILAR)
            {
                flush(&mut run, &mut runs);
            }
            run.push((group.to_vec(), shape));
        }
        flush(&mut run, &mut runs);
        runs
    }

    /// The runs under one parent, of the grouping (width and start) that puts the most of its
    /// children into runs, a wider one taken only when it puts `WIDER_GAIN` times as many as the
    /// best narrower one.
    fn runs_under(&mut self, parent: NodeId) -> Vec<Run> {
        let read = self.read_children(parent);
        // Children that hold nothing are passed over, unless none holds anything or one alone does.
        let filled: Vec<NodeId> = read
            .iter()
            .copied()
            .filter(|&id| !self.holds_nothing(id))
            .collect();
        let children = if filled.len() >= 2 { filled } else { read };
        if children.len() < 2 {
            return Vec::new();
        }
        let mut best = Vec::new();
        let mut best_covered = 0;
        for width in 1..=MAX_GROUP_WIDTH {
            let mut widest = None;
            let mut widest_covered = best_covered;
            for start in 0..width {
                let runs = self.runs_at(parent, &children, width, start);
                let covered: usize = runs.iter().map(|run| run.items.len() * width).sum();
                if covered > widest_covered {
                    widest_covered = covered;
                    widest = Some(runs);
                }
            }
            if let Some(runs) = widest
                && (width == 1 || widest_covered as f64 >= WIDER_GAIN * best_covered as f64)
            {
                best = runs;
                best_covered = widest_covered;
            }
        }
        best
    }

    /// The element and its ancestors up to `NEAR_LEVELS` above.
    fn near_of(&self, id: NodeId) -> Vec<NodeId> {
        let mut near = vec![id];
        let mut at = id;
        while near.len() <= NEAR_LEVELS {
            let Some(&parent) = self.parents.get(&at) else {
                break;
            };
            near.push(parent);
            at = parent;
        }
        near
    }

    /// The nearest element at or above `id` that is in `items`.
    fn holding_item_of(&self, id: NodeId, items: &IdSet) -> Option<NodeId> {
        let mut at = Some(id);
        while let Some(id) = at {
            if items.contains(&id) {
                return Some(id);
            }
            at = self.parents.get(&id).copied();
        }
        None
    }

    /// The lists read, items in page order, the longest first.
    fn lists(&mut self, parents: &[NodeId]) -> Vec<Found> {
        let mut runs = Vec::new();
        for &parent in parents {
            runs.extend(self.runs_under(parent));
        }
        runs.sort_by_key(|one| std::cmp::Reverse(one.items.len()));
        let mut lists: Vec<Joined> = Vec::new();
        let mut item_of = IdSet::default();
        for run in runs {
            let holder = self.holding_item_of(run.parent, &item_of);
            let run_elements: IdSet = run.items.iter().flatten().copied().collect();
            let run_near = self.near_of(run.parent);
            let home = lists.iter().position(|list| {
                list.width == run.width
                    && list.holder == holder
                    && likeness(&list.shape, &run.shape) >= SIMILAR
                    && run_near.iter().any(|above| list.near.contains(above))
                    && self.holding_item_of(list.parent, &run_elements).is_none()
            });
            match home {
                Some(at) => lists[at].items.extend(run.items),
                None => lists.push(Joined {
                    parent: run.parent,
                    width: run.width,
                    items: run.items,
                    shape: run.shape,
                    near: run_near.into_iter().collect(),
                    holder,
                }),
            }
            item_of.extend(run_elements);
        }
        self.join_sections(&mut lists, &item_of);
        lists
            .into_iter()
            .map(|list| {
                let mut items = list.items;
                items.sort_by_key(|item| {
                    item.first()
                        .and_then(|id| self.order.get(id))
                        .copied()
                        .unwrap_or(0)
                });
                let mut characters: Vec<usize> = items
                    .iter()
                    .map(|item| {
                        item.iter()
                            .map(|id| self.contents.get(id).map_or(0, |held| held.characters))
                            .sum()
                    })
                    .collect();
                characters.sort_unstable();
                let median = characters.get(characters.len() / 2).copied().unwrap_or(0);
                Found {
                    parent: list.parent,
                    weight: items.len() * median,
                    items,
                }
            })
            .collect()
    }

    /// Joins the lists that lie in the items of one list when that list is the page's sections, not
    /// its records.
    fn join_sections(&self, lists: &mut Vec<Joined>, item_of: &IdSet) {
        let mut outer_of: IdMap<usize> = IdMap::default();
        for (at, list) in lists.iter().enumerate() {
            for &element in list.items.iter().flatten() {
                outer_of.insert(element, at);
            }
        }
        let with_holder: Vec<usize> = (0..lists.len())
            .filter(|&at| lists[at].holder.is_some())
            .collect();
        let mut joined = vec![false; lists.len()];
        for &first in &with_holder {
            let Some(holder) = lists[first].holder else {
                continue;
            };
            if joined[first] {
                continue;
            }
            let Some(&outer) = outer_of.get(&holder) else {
                continue;
            };
            let alike: Vec<usize> = with_holder
                .iter()
                .copied()
                .filter(|&other| {
                    !joined[other]
                        && lists[other].width == lists[first].width
                        && lists[other]
                            .holder
                            .and_then(|holder| outer_of.get(&holder))
                            .is_some_and(|&at| at == outer)
                        && likeness(&lists[first].shape, &lists[other].shape) >= SIMILAR
                })
                .collect();
            let holders: IdSet = alike.iter().filter_map(|&at| lists[at].holder).collect();
            let items: usize = alike.iter().map(|&at| lists[at].items.len()).sum();
            if holders.len() < 2
                || items as f64 / holders.len() as f64 <= lists[outer].items.len() as f64
            {
                continue;
            }
            // The first alike in the lists' order takes the others' items.
            let (&into, others) = alike.split_first().expect("two alike lists");
            for &other in others {
                let moved = std::mem::take(&mut lists[other].items);
                lists[into].items.extend(moved);
                joined[other] = true;
            }
            let outer_parent = lists[outer].parent;
            lists[into].holder = self.holding_item_of(outer_parent, item_of);
        }
        let mut at = 0;
        lists.retain(|_| {
            at += 1;
            !joined[at - 1]
        });
    }

    /// Whether the caller leaves an element out, or one around it.
    fn is_left_out(&self, id: NodeId) -> bool {
        std::iter::once(self.node(id))
            .chain(self.node(id).ancestors())
            .any(|node| {
                self.reading
                    .facts(node)
                    .is_some_and(|facts| facts.state == State::Out)
            })
    }

    /// The page's main lists, the weightiest first (places in `lists`).
    fn main_lists(&self, lists: &[Found]) -> Vec<usize> {
        let with_text = |item: &Item| {
            item.iter().any(|id| {
                self.contents
                    .get(id)
                    .is_some_and(|held| held.characters > 0)
            })
        };
        let mut candidates: Vec<usize> = (0..lists.len())
            .filter(|&at| {
                lists[at]
                    .items
                    .iter()
                    .filter(|item| with_text(item))
                    .count()
                    >= MAIN_LIST_ITEMS
            })
            .collect();
        candidates.sort_by(|&one, &other| lists[other].weight.cmp(&lists[one].weight));
        let elements: IdMap<IdSet> = candidates
            .iter()
            .map(|&at| {
                (
                    lists[at].parent,
                    lists[at].items.iter().flatten().copied().collect(),
                )
            })
            .collect();
        // Whether `inner` is an element of one of `outer`'s items or under one.
        let is_inside = |inner: NodeId, outer: usize| {
            let Some(items) = elements.get(&lists[outer].parent) else {
                return false;
            };
            let mut at = Some(inner);
            while let Some(id) = at {
                if items.contains(&id) {
                    return true;
                }
                at = self.parents.get(&id).copied();
            }
            false
        };
        // Of a list and one inside its items, the inner one when it has more items, else the outer
        // one, in the place of the one it wins over.
        let mut chosen: Vec<usize> = Vec::new();
        for list in candidates {
            if let Some(outer) = chosen
                .iter()
                .position(|&one| is_inside(lists[list].parent, one))
            {
                if lists[list].items.len() > lists[chosen[outer]].items.len() {
                    chosen[outer] = list;
                }
                continue;
            }
            let inner: Vec<usize> = (0..chosen.len())
                .filter(|&at| is_inside(lists[chosen[at]].parent, list))
                .collect();
            match inner.first() {
                None => chosen.push(list),
                Some(&first) => {
                    if inner
                        .iter()
                        .all(|&at| lists[chosen[at]].items.len() <= lists[list].items.len())
                    {
                        chosen[first] = list;
                        for &at in inner[1..].iter().rev() {
                            chosen.remove(at);
                        }
                    }
                }
            }
        }
        let Some(&weightiest) = chosen.first() else {
            return chosen;
        };
        let least = MAIN_LIST_SHARE * lists[weightiest].weight as f64;
        chosen.retain(|&at| lists[at].weight as f64 >= least);
        chosen
    }

    /// Lists that sit inside an item of `outer` and repeat that item's own kind (the same tag).
    fn same_kind_lists_inside(&self, lists: &[Found], outer: &[usize]) -> Vec<usize> {
        let tag_of_list = |list: &Found| {
            list.items
                .first()
                .and_then(|item| item.first())
                .map(|&id| tag_of(self.node(id)))
        };
        let mut holding: IdMap<&str> = IdMap::default();
        for &at in outer {
            let Some(tag) = tag_of_list(&lists[at]) else {
                continue;
            };
            for &element in lists[at].items.iter().flatten() {
                holding.insert(element, tag);
            }
        }
        let mut taken: HashSet<usize> = outer.iter().copied().collect();
        let mut nested = Vec::new();
        let mut grew = true;
        while grew {
            grew = false;
            for (at, list) in lists.iter().enumerate() {
                if taken.contains(&at) || list.items.len() < 2 {
                    continue;
                }
                let Some(tag) = tag_of_list(list) else {
                    continue;
                };
                let mut above = self.parents.get(&list.parent).copied();
                let mut sits = false;
                while let Some(id) = above {
                    if holding.get(&id) == Some(&tag) {
                        sits = true;
                        break;
                    }
                    above = self.parents.get(&id).copied();
                }
                if !sits {
                    continue;
                }
                nested.push(at);
                taken.insert(at);
                for &element in list.items.iter().flatten() {
                    holding.insert(element, tag);
                }
                grew = true;
            }
        }
        nested
    }

    /// The replies alone under what they answer, in page order.
    fn lone_replies(
        &self,
        in_order: &[NodeId],
        holding: &mut IdSet,
        in_lists: &IdSet,
    ) -> Vec<NodeId> {
        let mut replies = Vec::new();
        for &inner in in_order {
            if !is_article(self.node(inner)) {
                continue;
            }
            let mut below = vec![inner];
            let mut outer = None;
            let mut above = self.parents.get(&inner).copied();
            while let Some(id) = above {
                if is_article(self.node(id)) {
                    outer = Some(id);
                    break;
                }
                below.push(id);
                above = self.parents.get(&id).copied();
            }
            let Some(outer) = outer else {
                continue;
            };
            if below.iter().any(|id| holding.contains(id))
                || self.holding_item_of(outer, holding).is_none()
            {
                continue;
            }
            // `below` runs from the inner article up to the outer one's child.
            let mut reply = inner;
            for &up in &below[1..] {
                if !self.shows_nothing_beside(up, reply) {
                    break;
                }
                reply = up;
            }
            if in_lists.contains(&reply) {
                continue;
            }
            holding.insert(reply);
            replies.push(reply);
        }
        replies
    }

    /// Whether `parent` shows nothing but its child `child`.
    fn shows_nothing_beside(&self, parent: NodeId, child: NodeId) -> bool {
        let characters = |id: NodeId| self.contents.get(&id).map_or(0, |held| held.characters);
        characters(parent) == characters(child)
            && self
                .read_children(parent)
                .into_iter()
                .all(|other| other == child || self.holds_nothing(other))
    }
}

/// Whether an element is an article: `<article>`, or one whose role is.
fn is_article(node: NodeRef<'_, Node>) -> bool {
    node.value().as_element().is_some_and(|element| {
        html_tag(element) == "article"
            || element
                .attr("role")
                .and_then(|role| role.split_ascii_whitespace().next())
                .is_some_and(|role| role.eq_ignore_ascii_case("article"))
    })
}

/// How alike two groups are: 1 for one class key, else the Jaccard index of their tag paths.
fn likeness(one: &Shape, other: &Shape) -> f64 {
    if one.class_key.is_some() && one.class_key == other.class_key {
        return 1.0;
    }
    let shared = shared_count(&one.paths, &other.paths);
    let all = one.paths.len() + other.paths.len() - shared;
    if all == 0 {
        1.0
    } else {
        shared as f64 / all as f64
    }
}

/// How many values two lists in order, each value once in each, share.
fn shared_count(one: &[u64], other: &[u64]) -> usize {
    let (mut at, mut other_at, mut shared) = (0, 0, 0);
    while at < one.len() && other_at < other.len() {
        match one[at].cmp(&other[other_at]) {
            std::cmp::Ordering::Less => at += 1,
            std::cmp::Ordering::Greater => other_at += 1,
            std::cmp::Ordering::Equal => {
                shared += 1;
                at += 1;
                other_at += 1;
            }
        }
    }
    shared
}

/// An element's tag in HTML (empty for another namespace's).
fn tag_of(node: NodeRef<'_, Node>) -> &str {
    node.value().as_element().map_or("", html_tag)
}

/// Elements of running text: a run of them is a text's paragraphs, never a list's items.
fn is_running_text(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "pre"
            | "blockquote"
            | "hr"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "a"
            | "abbr"
            | "b"
            | "bdi"
            | "bdo"
            | "cite"
            | "code"
            | "data"
            | "del"
            | "dfn"
            | "em"
            | "font"
            | "i"
            | "ins"
            | "kbd"
            | "label"
            | "mark"
            | "q"
            | "s"
            | "samp"
            | "small"
            | "span"
            | "strong"
            | "sub"
            | "sup"
            | "time"
            | "u"
            | "var"
            | "wbr"
            | "br"
            | "img"
            | "source"
    )
}

/// Whether an element is content the page draws whatever its text.
fn is_drawn(element: &Element) -> bool {
    match html_tag(element) {
        "img" | "picture" | "video" | "audio" | "canvas" | "iframe" | "object" | "embed"
        | "textarea" | "select" => true,
        "input" => element
            .attr("type")
            .is_none_or(|kind| !kind.trim().eq_ignore_ascii_case("hidden")),
        _ => false,
    }
}

/// FNV-1a's offset basis: where a hash of words starts.
const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

/// A hash carried on over a word's bytes (FNV-1a).
fn hash_word(start: u64, word: &str) -> u64 {
    word.bytes().fold(start, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
