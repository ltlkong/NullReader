//! Rule selectors indexed so few are tried per element, like a browser's style engine.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use scraper::node::Element as Markup;
use selectors::attr::{AttrSelectorOperator, ParsedAttrSelectorOperation, ParsedCaseSensitivity};
use selectors::parser::{Combinator, Component, Selector};

use super::select::Impl;

/// The names the page's elements carry.
#[derive(Default)]
pub(super) struct PageNames<'a> {
    ids: HashSet<&'a str>,
    classes: HashSet<&'a str>,
    tags: HashSet<String>,
    attributes: HashSet<String>,
}

impl<'a> PageNames<'a> {
    /// Takes in the names an element carries.
    pub(super) fn carried_by(&mut self, element: &'a Markup) {
        let tag = element.name();
        if !self.tags.contains(tag) {
            self.tags.insert(tag.to_ascii_lowercase());
        }
        for (name, _) in element.attrs() {
            if !self.attributes.contains(name) {
                self.attributes.insert(name.to_ascii_lowercase());
            }
        }
        if let Some(id) = element.attr("id").filter(|id| !id.is_empty()) {
            self.ids.insert(id);
        }
        self.classes.extend(element.classes());
    }
}

/// A name a component asks of an element: its tag, an id or a class.
enum Asked<'s> {
    Tag(&'s str),
    Id(&'s str),
    Class(&'s str),
}

/// An attribute a component asks of an element, by its name lowercased.
struct AskedAttribute<'s> {
    name: &'s str,
    asked: Option<Asked<'s>>,
    any_case: bool,
}

/// The attribute a component of a compound asks, when it asks one.
fn attribute_asked(component: &Component<Impl>) -> Option<AskedAttribute<'_>> {
    match component {
        Component::ID(id) => Some(AskedAttribute {
            name: "id",
            asked: Some(Asked::Id(&id.0)),
            any_case: false,
        }),
        Component::Class(class) => Some(AskedAttribute {
            name: "class",
            asked: Some(Asked::Class(&class.0)),
            any_case: false,
        }),
        Component::AttributeInNoNamespaceExists {
            local_name_lower, ..
        } => Some(AskedAttribute {
            name: &local_name_lower.0,
            asked: None,
            any_case: false,
        }),
        Component::AttributeInNoNamespace {
            local_name,
            operator,
            value,
            case_sensitivity,
        } => Some(by_value(
            &local_name.0,
            *operator,
            &value.0,
            *case_sensitivity,
        )),
        Component::AttributeOther(attribute) if attribute.namespace.is_none() => {
            Some(match &attribute.operation {
                ParsedAttrSelectorOperation::Exists => AskedAttribute {
                    name: &attribute.local_name_lower.0,
                    asked: None,
                    any_case: false,
                },
                ParsedAttrSelectorOperation::WithValue {
                    operator,
                    case_sensitivity,
                    value,
                } => by_value(
                    &attribute.local_name_lower.0,
                    *operator,
                    &value.0,
                    *case_sensitivity,
                ),
            })
        }
        _ => None,
    }
}

/// An attribute asked with a value: `[id=a]` asks the id `a`, `[class~=b]` the class `b`.
fn by_value<'s>(
    name: &'s str,
    operator: AttrSelectorOperator,
    value: &'s str,
    case_sensitivity: ParsedCaseSensitivity,
) -> AskedAttribute<'s> {
    let lower = if name.eq_ignore_ascii_case("id") {
        "id"
    } else if name.eq_ignore_ascii_case("class") {
        "class"
    } else {
        name
    };
    let asked = match (lower, operator) {
        _ if value.is_empty() => None,
        ("id", AttrSelectorOperator::Equal) => Some(Asked::Id(value)),
        ("class", AttrSelectorOperator::Includes) => Some(Asked::Class(value)),
        _ => None,
    };
    AskedAttribute {
        name,
        asked,
        any_case: case_sensitivity == ParsedCaseSensitivity::AsciiCaseInsensitive,
    }
}

/// A selector's compounds, in the order they are matched: its last first.
fn compounds(selector: &Selector<Impl>) -> impl Iterator<Item = &[Component<Impl>]> {
    selector
        .iter_raw_match_order()
        .as_slice()
        .split(|component| matches!(component, Component::Combinator(_)))
}

/// Whether a compound names a namespace, in which its tag is asked.
fn names_namespace(compound: &[Component<Impl>]) -> bool {
    compound.iter().any(|component| {
        matches!(
            component,
            Component::ExplicitAnyNamespace
                | Component::ExplicitNoNamespace
                | Component::DefaultNamespace(_)
                | Component::Namespace(..)
        )
    })
}

/// The names a compound asks of its element, with the tag first.
fn names_asked(compound: &[Component<Impl>]) -> impl Iterator<Item = Asked<'_>> {
    let tag = (!names_namespace(compound))
        .then(|| {
            compound.iter().find_map(|component| match component {
                Component::LocalName(name) => Some(Asked::Tag(&name.lower_name.0)),
                _ => None,
            })
        })
        .flatten();
    tag.into_iter().chain(
        compound
            .iter()
            .filter_map(attribute_asked)
            .filter_map(|attribute| attribute.asked),
    )
}

/// Whether no element of the page can match the selector.
pub(super) fn asks_missing_name(selector: &Selector<Impl>, names: &PageNames<'_>) -> bool {
    compounds(selector).any(|compound| {
        let tag_missing = !names_namespace(compound)
            && compound.iter().any(|component| {
                matches!(component, Component::LocalName(name) if !names.tags.contains(&*name.lower_name.0))
            });
        tag_missing
            || compound.iter().filter_map(attribute_asked).any(|attribute| {
                if !names.attributes.contains(attribute.name) {
                    return true;
                }
                match attribute.asked {
                    _ if attribute.any_case => false,
                    Some(Asked::Id(id)) => !names.ids.contains(id),
                    Some(Asked::Class(class)) => !names.classes.contains(class),
                    _ => false,
                }
            })
    })
}

/// A shelf a selector is filed on, and the name it is filed by there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shelf {
    Id,
    Class,
    Attribute,
    Tag,
}

/// The keys a selector is filed by.
fn filing_keys(selector: &Selector<Impl>) -> Option<Vec<(Shelf, String)>> {
    let last = compounds(selector).next()?;
    let mut by_shelf: [Option<(Shelf, String)>; 4] = Default::default();
    if !names_namespace(last) {
        for component in last {
            if let Component::LocalName(name) = component {
                by_shelf[3] = Some((Shelf::Tag, name.lower_name.0.to_string()));
            }
        }
    }
    for attribute in last.iter().filter_map(attribute_asked) {
        let key = match attribute.asked {
            Some(Asked::Id(id)) if !attribute.any_case => (0, (Shelf::Id, id.to_string())),
            Some(Asked::Class(class)) if !attribute.any_case => {
                (1, (Shelf::Class, class.to_string()))
            }
            _ => (2, (Shelf::Attribute, attribute.name.to_ascii_lowercase())),
        };
        by_shelf[key.0] = Some(key.1);
    }
    let lists = last.iter().find_map(|component| match component {
        Component::Is(list) | Component::Where(list) => list
            .slice()
            .iter()
            .map(filing_keys)
            .collect::<Option<Vec<_>>>()
            .map(|keys| keys.concat()),
        _ => None,
    });
    let [id, class, attribute, tag] = by_shelf;
    id.map(|key| vec![key])
        .or_else(|| class.map(|key| vec![key]))
        .or(lists)
        .or_else(|| attribute.map(|key| vec![key]))
        .or_else(|| tag.map(|key| vec![key]))
}

/// The selectors filed: each an entry's place, on the shelf of each name it is filed by (by
/// [`Shelf`]), or among the rest.
#[derive(Default)]
pub(super) struct Index {
    shelves: [HashMap<Box<str>, Vec<u32>>; 4],
    rest: Vec<u32>,
    /// The stamp each entry was last given as a candidate.
    stamps: Vec<u32>,
    stamp: u32,
}

impl Index {
    /// Files the selector of the entry at `at`.
    pub(super) fn file(&mut self, selector: &Selector<Impl>, at: u32) {
        if self.stamps.len() <= at as usize {
            self.stamps.resize(at as usize + 1, 0);
        }
        let Some(keys) = filing_keys(selector) else {
            self.rest.push(at);
            return;
        };
        for (shelf, name) in keys {
            self.shelves[shelf as usize]
                .entry(name.into_boxed_str())
                .or_default()
                .push(at);
        }
    }

    /// The entries that may match an element: those filed by a name it carries, and the rest, each
    /// once.
    pub(super) fn candidates(&mut self, element: &Markup, into: &mut Vec<u32>) {
        into.clear();
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.stamps.fill(0);
            self.stamp = 1;
        }
        let Self {
            shelves,
            rest,
            stamps,
            stamp,
        } = self;
        let mut give = |entries: &[u32]| {
            for &at in entries {
                let seen = &mut stamps[at as usize];
                if *seen != *stamp {
                    *seen = *stamp;
                    into.push(at);
                }
            }
        };
        give(rest);
        let on = |shelf: Shelf, name: &str| {
            shelves[shelf as usize]
                .get(name)
                .map_or(&[][..], Vec::as_slice)
        };
        give(on(Shelf::Tag, element.name()));
        if let Some(id) = element.attr("id").filter(|id| !id.is_empty()) {
            give(on(Shelf::Id, id));
        }
        if !shelves[Shelf::Class as usize].is_empty() {
            for class in element.classes() {
                give(on(Shelf::Class, class));
            }
        }
        if !shelves[Shelf::Attribute as usize].is_empty() {
            for (name, _) in element.attrs() {
                let name: Cow<'_, str> = if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
                    Cow::Owned(name.to_ascii_lowercase())
                } else {
                    Cow::Borrowed(name)
                };
                give(on(Shelf::Attribute, &name));
            }
        }
    }
}

/// A name the ancestor filter counts: its kind and the name lowercased, hashed.
fn filter_name(kind: u8, name: &str) -> u64 {
    // FNV-1a.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in std::iter::once(kind).chain(name.bytes().map(|byte| byte.to_ascii_lowercase())) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

const TAG: u8 = b't';
const ID: u8 = b'#';
const CLASS: u8 = b'.';

/// The names a selector asks of its element's ancestors.
pub(super) fn ancestor_names(selector: &Selector<Impl>) -> Box<[u64]> {
    let components = selector.iter_raw_match_order().as_slice();
    let mut names = Vec::new();
    let mut on_ancestor = false;
    let mut from = 0;
    loop {
        let end = components[from..]
            .iter()
            .position(|component| matches!(component, Component::Combinator(_)))
            .map_or(components.len(), |at| from + at);
        if on_ancestor {
            for asked in names_asked(&components[from..end]) {
                names.push(match asked {
                    Asked::Tag(tag) => filter_name(TAG, tag),
                    Asked::Id(id) => filter_name(ID, id),
                    Asked::Class(class) => filter_name(CLASS, class),
                });
            }
        }
        match components.get(end) {
            Some(Component::Combinator(Combinator::Descendant | Combinator::Child)) => {
                on_ancestor = true;
            }
            Some(Component::Combinator(Combinator::NextSibling | Combinator::LaterSibling)) => {
                on_ancestor = false;
            }
            _ => break,
        }
        from = end + 1;
    }
    names.into_boxed_slice()
}

/// The names asked of ancestors that the elements a walk is in carry.
pub(super) struct Ancestors {
    asked: HashSet<u64>,
    counts: HashMap<u64, u32>,
    /// The names of each element entered and not left, the last last.
    entered: Vec<u64>,
    /// Where each element's names start in `entered`.
    starts: Vec<usize>,
}

impl Ancestors {
    /// A filter counting the names `asked` (those [`ancestor_names`] gave).
    pub(super) fn new(asked: HashSet<u64>) -> Self {
        Self {
            asked,
            counts: HashMap::new(),
            entered: Vec::new(),
            starts: Vec::new(),
        }
    }

    /// Counts the names `element` carries that are asked: the walk goes into it.
    pub(super) fn enter(&mut self, element: &Markup) {
        self.starts.push(self.entered.len());
        if self.asked.is_empty() {
            return;
        }
        let names = std::iter::once(filter_name(TAG, element.name()))
            .chain(
                element
                    .attr("id")
                    .filter(|id| !id.is_empty())
                    .map(|id| filter_name(ID, id)),
            )
            .chain(element.classes().map(|class| filter_name(CLASS, class)));
        for name in names {
            if self.asked.contains(&name) {
                *self.counts.entry(name).or_default() += 1;
                self.entered.push(name);
            }
        }
    }

    /// Takes off the names of the element entered last: the walk leaves it.
    pub(super) fn leave(&mut self) {
        let Some(start) = self.starts.pop() else {
            return;
        };
        for name in self.entered.drain(start..) {
            if let Some(count) = self.counts.get_mut(&name) {
                *count -= 1;
                if *count == 0 {
                    self.counts.remove(&name);
                }
            }
        }
    }

    /// Whether the elements the walk is in carry every one of `names`.
    pub(super) fn carry_all(&self, names: &[u64]) -> bool {
        names.iter().all(|name| self.counts.contains_key(name))
    }
}
