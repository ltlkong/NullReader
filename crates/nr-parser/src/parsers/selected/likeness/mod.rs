//! How alike elements are, compared on the parsed document.

mod text;

use std::collections::BTreeMap;

use nr_shared::element_traces::{ElementTrace, ParentTrace};

use self::text::{Grams, cut};
use super::dom::{Kind, NodeTable};
use page_reading::collapsed;

/// The least likeness to its kept trace, 0 to 1, the most alike element must have to be taken for
/// the element its selector no longer finds.
pub(crate) const REFIND_MIN_LIKENESS: f64 = 0.75;
/// How much more alike, 0 to 1, the element taken must be than the next most alike.
pub(crate) const REFIND_MIN_MARGIN: f64 = 0.15;
/// How much of their attribute names and class words, 0 to 1, an element must share with another to
/// be like it.
pub(crate) const LIKE_MIN_OVERLAP: f64 = 0.8;

/// Characters of an attribute's value or of a text a trace keeps, and attributes.
const TRACED_CHARACTERS: usize = 200;
const TRACED_ATTRIBUTES: usize = 30;
/// Tags a trace's path, siblings and children keep.
const TRACED_TAGS: usize = 40;
/// The steps of a place compared.
const PLACE_STEPS: usize = 3;

/// The element most like a kept trace, how like it it is, 0 to 1, and how like it the next most
/// alike element is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MostAlike {
    pub element: u32,
    pub likeness: f64,
    pub runner_up: f64,
}

impl MostAlike {
    /// Whether it is taken for the element its trace was kept of.
    pub(crate) fn is_refound(&self) -> bool {
        self.likeness >= REFIND_MIN_LIKENESS && self.likeness - self.runner_up >= REFIND_MIN_MARGIN
    }
}

/// The kind of an element, as elements like it share it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LikeKind<'h> {
    /// Its tag, its parent's and its grandparent's; none written empty.
    up: [&'h str; 3],
    /// How many elements hold it.
    depth: u32,
    names: Vec<&'h str>,
    classes: Vec<&'h str>,
}

/// Element likeness read on one page: what it reads of the page's elements is read once a page.
pub(crate) struct Likeness<'d, 'h> {
    dom: &'d NodeTable<'h>,
    /// Each element's position among its parent's child elements.
    index: Vec<u32>,
    /// How many elements hold each element.
    depth: Vec<u32>,
    /// Each element's place, once read.
    places: Vec<Option<String>>,
}

impl<'d, 'h> Likeness<'d, 'h> {
    /// Likeness read on `dom`.
    pub(crate) fn new(dom: &'d NodeTable<'h>) -> Self {
        let nodes = dom.end(0) as usize;
        let mut index = vec![0; nodes];
        let mut depth = vec![0; nodes];
        // A parent comes before its children in document order.
        for n in 0..nodes as u32 {
            if let Some(parent) = dom.parent_element(n) {
                depth[n as usize] = depth[parent as usize] + 1;
            }
            for (at, child) in dom.child_elements(n).enumerate() {
                index[child as usize] = at as u32;
            }
        }
        Self {
            dom,
            index,
            depth,
            places: vec![None; nodes],
        }
    }

    /// The page read.
    pub(crate) fn dom(&self) -> &'d NodeTable<'h> {
        self.dom
    }

    /// Element `n`'s trace.
    pub(crate) fn trace_of(&mut self, n: u32) -> ElementTrace {
        let dom = self.dom;
        let parent = dom.parent_element(n);
        let at = self.index[n as usize] as usize;
        ElementTrace {
            tag: tag_of(dom, n),
            attributes: attributes_of(dom, n),
            text: own_text_of(dom, n),
            path: path_of(dom, n),
            place: self.place_of(n).to_string(),
            parent: parent.map(|p| ParentTrace {
                tag: tag_of(dom, p),
                attributes: attributes_of(dom, p),
            }),
            siblings: parent.map_or_else(String::new, |p| {
                tags(
                    dom.child_elements(p)
                        .take(TRACED_TAGS + 1)
                        .enumerate()
                        .filter(|&(index, _)| index != at)
                        .map(|(_, sibling)| sibling)
                        .take(TRACED_TAGS),
                    dom,
                )
            }),
            children: tags(dom.child_elements(n).take(TRACED_TAGS), dom),
        }
    }

    /// Element `n`'s place: its position among its siblings and each of its ancestors' among
    /// theirs, from below the root down, dot-separated.
    fn place_of(&mut self, n: u32) -> &str {
        let dom = self.dom;
        let mut unknown = Vec::new();
        let mut at = Some(n);
        while let Some(one) = at {
            if self.places[one as usize].is_some() {
                break;
            }
            unknown.push(one);
            at = dom.parent_element(one);
        }
        for one in unknown.into_iter().rev() {
            let place = match dom.parent_element(one) {
                None => String::new(),
                Some(parent) => {
                    let above = self.places[parent as usize].as_deref().unwrap_or_default();
                    let index = self.index[one as usize];
                    if above.is_empty() {
                        index.to_string()
                    } else {
                        format!("{above}.{index}")
                    }
                }
            };
            self.places[one as usize] = Some(place);
        }
        self.places[n as usize].as_deref().unwrap_or_default()
    }

    /// The element of the page most like `trace`, shown or not, with its likeness and the next most
    /// alike's.
    pub(crate) fn most_alike(&mut self, trace: &ElementTrace) -> Option<MostAlike> {
        let dom = self.dom;
        let body = dom.body()?;
        let kept = Kept::of(trace);
        let mut best: Option<(u32, f64)> = None;
        let mut runner_up = 0.0;
        for n in dom.descendants(body) {
            if !dom.is_element(n) {
                continue;
            }
            let likeness = kept.likeness_to(&self.trace_of(n));
            match best {
                Some((_, most)) if likeness <= most => {
                    if likeness > runner_up {
                        runner_up = likeness;
                    }
                }
                _ => {
                    if let Some((_, most)) = best {
                        runner_up = most;
                    }
                    best = Some((n, likeness));
                }
            }
        }
        best.map(|(element, likeness)| MostAlike {
            element,
            likeness,
            runner_up,
        })
    }

    /// Element `n`'s kind.
    pub(crate) fn kind_of(&self, n: u32) -> LikeKind<'h> {
        let dom = self.dom;
        let parent = dom.parent_element(n);
        let grandparent = parent.and_then(|p| dom.parent_element(p));
        LikeKind {
            up: [
                dom.name(n),
                parent.map_or("", |p| dom.name(p)),
                grandparent.map_or("", |g| dom.name(g)),
            ],
            depth: self.depth[n as usize],
            names: dom.attributes(n).iter().map(|&(name, _)| name).collect(),
            classes: classes_of(dom, n),
        }
    }

    /// The elements of the page like `kind` ([`LIKE_MIN_OVERLAP`] alike), shown or not, in document
    /// order, at most `most`.
    pub(crate) fn of_kind(&self, kind: &LikeKind<'h>, most: usize) -> Vec<u32> {
        let dom = self.dom;
        let mut like = Vec::new();
        for n in dom.elements() {
            if like.len() == most {
                break;
            }
            if dom.name(n) != kind.up[0] || self.depth[n as usize] != kind.depth {
                continue;
            }
            let its = self.kind_of(n);
            if its.up != kind.up {
                continue;
            }
            let shared =
                0.5 * overlap(&kind.names, &its.names) + 0.5 * overlap(&kind.classes, &its.classes);
            if shared < LIKE_MIN_OVERLAP {
                continue;
            }
            like.push(n);
        }
        like
    }
}

/// A kept trace, its texts' bigrams counted once for every element it is compared with.
struct Kept<'k> {
    trace: &'k ElementTrace,
    names: Grams,
    path: Grams,
    class: Option<Grams>,
    parent: Option<(Grams, Option<Grams>)>,
    siblings: Option<Grams>,
    children: Option<Grams>,
    /// Its attribute values but class.
    values: Vec<(&'k str, &'k str)>,
}

impl<'k> Kept<'k> {
    fn of(trace: &'k ElementTrace) -> Self {
        let filled = |text: &str| (!text.is_empty()).then(|| Grams::of(text));
        Self {
            trace,
            names: Grams::of(names_of(&trace.attributes)),
            path: Grams::of(trace.path.as_str()),
            class: class_of(&trace.attributes).and_then(filled),
            parent: trace.parent.as_ref().map(|parent| {
                (
                    Grams::of(names_of(&parent.attributes)),
                    class_of(&parent.attributes).and_then(filled),
                )
            }),
            siblings: filled(&trace.siblings),
            children: filled(&trace.children),
            values: trace
                .attributes
                .iter()
                .filter(|(name, _)| *name != "class")
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect(),
        }
    }

    /// How like the kept element `candidate` is, 0 to 1: kind, identity and place weigh alike.
    fn likeness_to(&self, candidate: &ElementTrace) -> f64 {
        let kind = self.kind_likeness(candidate);
        let place = self.place_likeness(candidate);
        match self.identity_likeness(candidate) {
            Some(identity) => (kind + identity + place) / 3.0,
            None => f64::midpoint(kind, place),
        }
    }

    /// Its kind: what it shares with elements like it.
    fn kind_likeness(&self, candidate: &ElementTrace) -> f64 {
        let mut checks = Checks::default();
        checks.push(same(self.trace.tag == candidate.tag));
        checks.push(self.names.likeness(&names_of(&candidate.attributes)));
        checks.push(self.path.likeness(&candidate.path));
        if let Some(class) = &self.class {
            checks.push(class.likeness(class_of(&candidate.attributes).unwrap_or_default()));
        }
        match (&self.trace.parent, &self.parent, &candidate.parent) {
            (Some(kept), Some((names, class)), Some(parent)) => {
                checks.push(same(kept.tag == parent.tag));
                checks.push(names.likeness(&names_of(&parent.attributes)));
                if let Some(class) = class {
                    checks.push(class.likeness(class_of(&parent.attributes).unwrap_or_default()));
                }
            }
            (None, _, None) => {}
            _ => checks.push(0.0),
        }
        if let Some(siblings) = &self.siblings {
            checks.push(siblings.likeness(&candidate.siblings));
        }
        if let Some(children) = &self.children {
            checks.push(children.likeness(&candidate.children));
        }
        checks.mean()
    }

    /// Its identity: what tells it from elements like it, its own text and its attribute values but
    /// class, each the same or not.
    fn identity_likeness(&self, candidate: &ElementTrace) -> Option<f64> {
        let mut checks = Checks::default();
        if !self.trace.text.is_empty() {
            checks.push(same(self.trace.text == candidate.text));
        }
        if !self.values.is_empty() {
            let alike = self
                .values
                .iter()
                .filter(|(name, value)| {
                    candidate.attributes.get(*name).map(String::as_str) == Some(*value)
                })
                .count();
            checks.push(alike as f64 / self.values.len() as f64);
        }
        (checks.count > 0).then(|| checks.mean())
    }

    /// Its place: the share of its last [`PLACE_STEPS`] positions that are the same.
    fn place_likeness(&self, candidate: &ElementTrace) -> f64 {
        let kept: Vec<&str> = self.trace.place.split('.').collect();
        let steps: Vec<&str> = candidate.place.split('.').collect();
        let same = (1..=PLACE_STEPS)
            .filter(|&up| {
                up <= kept.len()
                    && up <= steps.len()
                    && kept[kept.len() - up] == steps[steps.len() - up]
            })
            .count();
        same as f64 / PLACE_STEPS as f64
    }
}

/// Checks summed in order, for their mean.
#[derive(Default)]
struct Checks {
    sum: f64,
    count: usize,
}

impl Checks {
    fn push(&mut self, check: f64) {
        self.sum += check;
        self.count += 1;
    }

    fn mean(&self) -> f64 {
        self.sum / self.count as f64
    }
}

fn same(yes: bool) -> f64 {
    if yes { 1.0 } else { 0.0 }
}

/// An element's tag as a trace keeps it: lower case.
fn tag_of(dom: &NodeTable<'_>, n: u32) -> String {
    dom.name(n).to_lowercase()
}

/// Elements' tags, space-separated.
fn tags(elements: impl Iterator<Item = u32>, dom: &NodeTable<'_>) -> String {
    elements
        .map(|n| tag_of(dom, n))
        .collect::<Vec<_>>()
        .join(" ")
}

/// An element's attributes but the empty ones, whitespace collapsed, each value cut, the first
/// [`TRACED_ATTRIBUTES`] only.
fn attributes_of(dom: &NodeTable<'_>, n: u32) -> BTreeMap<String, String> {
    let mut attributes = BTreeMap::new();
    for &(name, value) in dom.attributes(n) {
        let value = cut(collapsed([value]), TRACED_CHARACTERS);
        if value.is_empty() {
            continue;
        }
        attributes.insert(name.to_string(), value);
        if attributes.len() == TRACED_ATTRIBUTES {
            break;
        }
    }
    attributes
}

/// An element's own text: its text nodes', not its children's, joined by a space, collapsed and
/// cut.
fn own_text_of(dom: &NodeTable<'_>, n: u32) -> String {
    let texts: Vec<&str> = dom
        .children(n)
        .filter(|&child| dom.kind(child) == Kind::Text)
        .map(|child| dom.data(child))
        .collect();
    cut(collapsed([texts.join(" ").as_str()]), TRACED_CHARACTERS)
}

/// The tags from the document's root down to an element, the nearest [`TRACED_TAGS`],
/// space-separated.
fn path_of(dom: &NodeTable<'_>, n: u32) -> String {
    let mut up: Vec<u32> = std::iter::successors(Some(n), |&at| dom.parent_element(at))
        .take(TRACED_TAGS)
        .collect();
    up.reverse();
    tags(up.into_iter(), dom)
}

/// An element's class words.
fn classes_of<'h>(dom: &NodeTable<'h>, n: u32) -> Vec<&'h str> {
    let mut classes: Vec<&'h str> = dom
        .attribute(n, "class")
        .map_or_default(|class| class.split_ascii_whitespace().collect());
    let mut seen = std::collections::HashSet::new();
    classes.retain(|class| seen.insert(*class));
    classes
}

/// A trace's attribute names, sorted, space-separated.
fn names_of(attributes: &BTreeMap<String, String>) -> String {
    attributes
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ")
}

/// A trace's class, when it keeps one.
fn class_of(attributes: &BTreeMap<String, String>) -> Option<&str> {
    attributes.get("class").map(String::as_str)
}

/// How much two sets share, 0 to 1 (Jaccard); two empty sets are the same.
fn overlap(first: &[&str], second: &[&str]) -> f64 {
    let mut union: Vec<&str> = first.iter().chain(second).copied().collect();
    union.sort_unstable();
    union.dedup();
    if union.is_empty() {
        return 1.0;
    }
    let mut both: Vec<&str> = first
        .iter()
        .copied()
        .filter(|one| second.contains(one))
        .collect();
    both.sort_unstable();
    both.dedup();
    both.len() as f64 / union.len() as f64
}

#[cfg(test)]
#[path = "../../../../tests/unit/parsers/selected/likeness/mod.rs"]
mod tests;
