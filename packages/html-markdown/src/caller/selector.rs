//! CSS selectors, the caller's to match elements with, and a set of them compiled once by the
//! caller, of which the option is given those whose elements are left out.

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use ego_tree::NodeRef;
use scraper::error::SelectorErrorKind;
use scraper::selector::{Parser, Simple};
use scraper::{ElementRef, Node};
use selectors::matching::{
    MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, QuirksMode,
    SelectorCaches, matches_selector,
};
use selectors::parser::{Component, ParseRelative, SelectorList};

/// A compiled selector list: an element matches it when it matches one of the list's selectors.
#[derive(Clone, Debug)]
pub struct Selector {
    list: SelectorList<Simple>,
}

impl Selector {
    /// A selector list compiled; an error for one that is not valid CSS.
    ///
    /// # Errors
    /// [`SelectorError`], saying why, when `css` is not a valid selector list.
    pub fn parse(css: &str) -> Result<Self, SelectorError> {
        let mut input = cssparser::Parser::new(css);
        SelectorList::parse(&Parser, &mut input, ParseRelative::No)
            .map(|list| Self { list })
            .map_err(|error| SelectorError {
                message: SelectorErrorKind::from(error).to_string(),
            })
    }

    /// Whether an element matches it.
    pub(crate) fn matches(&self, element: &ElementRef<'_>) -> bool {
        let mut caches = SelectorCaches::default();
        let mut context = matching_context(&mut caches);
        self.list
            .slice()
            .iter()
            .any(|selector| matches_selector(selector, 0, None, element, &mut context))
    }
}

impl FromStr for Selector {
    type Err = SelectorError;

    fn from_str(css: &str) -> Result<Self, SelectorError> {
        Self::parse(css)
    }
}

/// The selectors filed under a key.
fn filed<'m, 's>(bucket: Option<&'m Vec<&'s Compiled>>) -> impl Iterator<Item = &'s Compiled> + 'm {
    bucket.into_iter().flatten().copied()
}

/// A tag's or an attribute's name in lower case, as selectors name those of HTML elements.
fn lower_case(name: &str) -> std::borrow::Cow<'_, str> {
    if name.bytes().any(|b| b.is_ascii_uppercase()) {
        name.to_ascii_lowercase().into()
    } else {
        name.into()
    }
}

/// Why a selector does not compile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectorError {
    message: String,
}

impl fmt::Display for SelectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a valid selector: {}", self.message)
    }
}

impl std::error::Error for SelectorError {}

fn matching_context(caches: &mut SelectorCaches) -> MatchingContext<'_, Simple> {
    MatchingContext::new(
        MatchingMode::Normal,
        None,
        caches,
        QuirksMode::NoQuirks,
        NeedsSelectorFlags::No,
        MatchingForInvalidation::No,
    )
}

type Compiled = selectors::parser::Selector<Simple>;

/// What a selector is filed by.
#[derive(Debug)]
enum Key {
    Id(String),
    Class(String),
    Tag(String),
    Attribute(String),
    Rest,
}

impl Key {
    fn of(selector: &Compiled) -> Self {
        let mut tag = None;
        let mut class = None;
        let mut id = None;
        let mut attribute = None;
        for component in selector.iter() {
            match component {
                Component::ID(name) => id = id.or(Some(name.0.to_string())),
                Component::Class(name) => class = class.or(Some(name.0.to_string())),
                Component::LocalName(name) => tag = tag.or(Some(name.lower_name.0.to_string())),
                // An attribute of no namespace: the element has one of that name or it does not
                // match.
                Component::AttributeInNoNamespaceExists {
                    local_name_lower, ..
                } => attribute = attribute.or(Some(local_name_lower.0.to_string())),
                Component::AttributeInNoNamespace { local_name, .. } => {
                    attribute = attribute.or(Some(local_name.0.to_string()));
                }
                _ => {}
            }
        }
        match (id, class, tag, attribute) {
            (Some(id), ..) => Self::Id(id),
            (None, Some(class), ..) => Self::Class(class),
            (None, None, Some(tag), _) => Self::Tag(tag),
            (None, None, None, Some(attribute)) => Self::Attribute(attribute),
            (None, None, None, None) => Self::Rest,
        }
    }
}

/// A selector of a set, with what it is filed by.
struct Filed {
    selector: Compiled,
    key: Key,
}

/// Selectors compiled once, each text at its place in the texts the set was compiled of.
#[derive(Default)]
pub struct SelectorSet {
    filed: Vec<Filed>,
    /// For each text's place, where its selectors end in `filed`; a text that does not compile has
    /// none.
    ends: Vec<usize>,
}

impl fmt::Debug for SelectorSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SelectorSet")
            .field("texts", &self.ends.len())
            .field("selectors", &self.filed.len())
            .finish()
    }
}

impl SelectorSet {
    /// The selectors compiled, each text at its place in `css`; one that does not compile matches
    /// nothing.
    pub fn new(css: &[&str]) -> Self {
        let mut set = Self::default();
        for one in css {
            if let Ok(compiled) = Selector::parse(one) {
                set.filed
                    .extend(compiled.list.slice().iter().map(|selector| Filed {
                        key: Key::of(selector),
                        selector: selector.clone(),
                    }));
            }
            set.ends.push(set.filed.len());
        }
        set
    }

    /// How many texts it was compiled of.
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    /// Whether it was compiled of no text.
    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    /// Whether the text at `place` compiled: one that did not matches nothing.
    pub fn compiled(&self, place: usize) -> bool {
        !self.selectors_at(place).is_empty()
    }

    /// The selectors of the texts at `places`, filed for matching: what one page is given.
    pub fn choose(&self, places: impl IntoIterator<Item = usize>) -> Chosen<'_> {
        let mut chosen = Chosen::default();
        chosen.add(self, places);
        chosen
    }

    /// All its selectors, filed for matching.
    pub fn all(&self) -> Chosen<'_> {
        self.choose(0..self.len())
    }

    fn selectors_at(&self, place: usize) -> &[Filed] {
        let Some(&end) = self.ends.get(place) else {
            return &[];
        };
        let start = place.checked_sub(1).map_or(0, |before| self.ends[before]);
        &self.filed[start..end]
    }
}

/// Selectors of a [`SelectorSet`] chosen for one page, filed by what their last compound needs.
#[derive(Default)]
pub struct Chosen<'s> {
    by_id: HashMap<&'s str, Vec<&'s Compiled>>,
    by_class: HashMap<&'s str, Vec<&'s Compiled>>,
    by_tag: HashMap<&'s str, Vec<&'s Compiled>>,
    by_attribute: HashMap<&'s str, Vec<&'s Compiled>>,
    rest: Vec<&'s Compiled>,
    /// How many selectors were chosen.
    count: usize,
}

impl fmt::Debug for Chosen<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Chosen")
            .field("selectors", &self.count)
            .finish()
    }
}

impl<'s> Chosen<'s> {
    /// How many selectors were chosen.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether none was chosen.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The selectors of the texts at `places` of `set` chosen too.
    pub fn add(&mut self, set: &'s SelectorSet, places: impl IntoIterator<Item = usize>) {
        for place in places {
            for filed in set.selectors_at(place) {
                self.file(filed);
            }
        }
    }

    fn file(&mut self, filed: &'s Filed) {
        let selector = &filed.selector;
        match &filed.key {
            Key::Id(id) => self.by_id.entry(id).or_default().push(selector),
            Key::Class(class) => self.by_class.entry(class).or_default().push(selector),
            Key::Tag(tag) => self.by_tag.entry(tag).or_default().push(selector),
            Key::Attribute(attribute) => self
                .by_attribute
                .entry(attribute)
                .or_default()
                .push(selector),
            Key::Rest => self.rest.push(selector),
        }
        self.count += 1;
    }

    /// Whether an element matches one of the selectors.
    pub(crate) fn matches(&self, node: NodeRef<'_, Node>) -> bool {
        if self.count == 0 {
            return false;
        }
        let Some(element) = ElementRef::wrap(node) else {
            return false;
        };
        let value = element.value();
        let mut candidates = filed(value.id().and_then(|id| self.by_id.get(id)))
            .chain(
                value
                    .classes()
                    .flat_map(|class| filed(self.by_class.get(class))),
            )
            .chain(filed(self.by_tag.get(&*lower_case(value.name()))))
            .chain(
                value
                    .attrs()
                    .flat_map(|(name, _)| filed(self.by_attribute.get(&*lower_case(name)))),
            )
            .chain(self.rest.iter().copied())
            .peekable();
        if candidates.peek().is_none() {
            return false;
        }
        let mut caches = SelectorCaches::default();
        let mut context = matching_context(&mut caches);
        candidates.any(|selector| matches_selector(selector, 0, None, &element, &mut context))
    }
}
