//! How one selector is read, given the page and the site's kept trace; what a site learns of a
//! selector from one page, and whether a missing one is refound by its trace.

use nr_shared::element_traces::{ElementTrace, KeptElement, Presence};
use nr_shared::model::{Query, Selector};

use super::dom::{self, Found, Item, Kind, NodeTable};
use super::likeness::Likeness;
use super::shape::Value;
use page_reading::collapsed;

/// The most elements a selector read as a list (`all`) is found again as.
pub(crate) const MOST_REFOUND: usize = 1000;

/// Elements whose text is not shown: raw text, and templates.
const UNSHOWN_TEXT: [&str; 4] = ["script", "style", "noscript", "template"];

/// One selector read on the page: what came of it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SelectorRead {
    /// It could not be read, for this reason.
    Failed(String),
    /// Its selector found what it reads: its value, and what the site learns of it.
    Found { value: Value, learned: Learned },
    /// Its selector found nothing, and its kept trace found its element again.
    Refound {
        value: Value,
        alike: f64,
        learned: Learned,
    },
    /// Neither its selector nor its trace found it.
    Missing { value: Value, learned: Learned },
}

impl SelectorRead {
    /// Its value; null when it failed.
    pub(crate) fn value(&self) -> Value {
        match self {
            Self::Failed(_) => Value::One(None),
            Self::Found { value, .. }
            | Self::Refound { value, .. }
            | Self::Missing { value, .. } => value.clone(),
        }
    }

    /// Whether it read a value, by its selector or its trace.
    pub(crate) fn read_some(&self) -> bool {
        matches!(self, Self::Found { .. } | Self::Refound { .. })
    }
}

/// `selector` read on the page `likeness` reads, by what the site `kept` of it when its selector
/// finds nothing.
pub(crate) fn read_selector(
    likeness: &mut Likeness<'_, '_>,
    selector: &Selector,
    kept: &KeptElement,
) -> SelectorRead {
    let dom = likeness.dom();
    let found = match found_by(dom, selector) {
        Ok(found) => found,
        Err(why) => return SelectorRead::Failed(why),
    };
    let elements: Vec<u32> = match &found {
        Found::Value(_) => Vec::new(),
        Found::Nodes(items) => items
            .iter()
            .filter_map(|item| match *item {
                Item::Node(n) if dom.is_element(n) => Some(n),
                _ => None,
            })
            .collect(),
    };
    if !matches!(&found, Found::Nodes(items) if items.is_empty()) {
        let trace = elements.first().map(|&first| likeness.trace_of(first));
        let lacking = selector.all && some_items_lack(likeness, &elements);
        let seen = if lacking { Seen::Some } else { Seen::All };
        return SelectorRead::Found {
            value: value_from(dom, &found, selector),
            learned: learned_of(kept, trace, seen),
        };
    }
    let learned = learned_of(kept, None, Seen::None);
    let refound = match &kept.trace {
        Some(trace) if may_refind(kept) => refound_on(likeness, &trace.trace, selector.all),
        _ => None,
    };
    match refound {
        Some((elements, alike)) => SelectorRead::Refound {
            value: value_from(
                dom,
                &Found::Nodes(elements.into_iter().map(Item::Node).collect()),
                selector,
            ),
            alike,
            learned,
        },
        None => SelectorRead::Missing {
            value: value_from(dom, &found, selector),
            learned,
        },
    }
}

/// What a selector finds: a CSS selector's elements, in document order, or an XPath's nodes or
/// value.
fn found_by(dom: &NodeTable<'_>, selector: &Selector) -> Result<Found, String> {
    match selector.query() {
        None => Err("a css selector or an xpath, one of them".into()),
        Some(Query::Css(css)) => {
            let compiled = scraper::Selector::parse(css)
                .map_err(|err| format!("css is no CSS selector: {err}"))?;
            Ok(Found::Nodes(
                dom.elements()
                    .filter(|&n| {
                        dom.element(n)
                            .is_some_and(|element| compiled.matches(&element))
                    })
                    .map(Item::Node)
                    .collect(),
            ))
        }
        Some(Query::XPath(xpath)) => dom::evaluate(dom, xpath),
    }
}

/// One node's value: an element's attribute as written (none when it has none), its HTML as the
/// page wrote it (an iframe holding its frame with its `srcdoc`, the frame not written twice:
/// [`doc_markdown::html_as_written`]), or its text.
fn value_of(dom: &NodeTable<'_>, item: Item, selector: &Selector) -> Option<String> {
    match item {
        Item::Attribute { owner, index } => Some(
            dom.attributes(owner)
                .get(index as usize)
                .map_or_default(|&(_, value)| collapsed([value])),
        ),
        Item::Node(n) if !dom.is_element(n) => Some(collapsed([dom.data(n)])),
        Item::Node(n) => match &selector.attribute {
            Some(name) => dom.attribute(n, name).map(String::from),
            None if selector.html => dom.element(n).map(doc_markdown::html_as_written),
            None => Some(text_of(dom, n)),
        },
    }
}

/// The text under an element as written, but what shows no text ([`UNSHOWN_TEXT`]), its whitespace
/// collapsed.
fn text_of(dom: &NodeTable<'_>, n: u32) -> String {
    let mut runs = Vec::new();
    let (mut at, end) = (n + 1, dom.end(n));
    while at < end {
        match dom.kind(at) {
            Kind::Text => {
                runs.push(dom.data(at));
                at += 1;
            }
            Kind::Element if UNSHOWN_TEXT.contains(&dom.name(at)) => at = dom.end(at),
            _ => at += 1,
        }
    }
    collapsed(runs)
}

/// A selector's value from what it found.
fn value_from(dom: &NodeTable<'_>, found: &Found, selector: &Selector) -> Value {
    match found {
        Found::Value(value) if selector.all => Value::All(vec![value.clone()]),
        Found::Value(value) => Value::One(Some(value.clone())),
        Found::Nodes(items) if selector.all => Value::All(
            items
                .iter()
                .filter_map(|&item| value_of(dom, item, selector))
                .collect(),
        ),
        Found::Nodes(items) => Value::One(
            items
                .first()
                .and_then(|&item| value_of(dom, item, selector)),
        ),
    }
}

/// The elements a selector that found nothing is read as by its kept `trace`.
pub(crate) fn refound_on(
    likeness: &mut Likeness<'_, '_>,
    trace: &ElementTrace,
    all: bool,
) -> Option<(Vec<u32>, f64)> {
    let best = likeness.most_alike(trace)?;
    if !best.is_refound() {
        return None;
    }
    let elements = if all {
        likeness.of_kind(&likeness.kind_of(best.element), MOST_REFOUND)
    } else {
        vec![best.element]
    };
    Some((elements, (best.likeness * 100.0).round() / 100.0))
}

/// Whether the list a selector read as one lacks it on some of its items.
pub(crate) fn some_items_lack(likeness: &Likeness<'_, '_>, found: &[u32]) -> bool {
    let dom = likeness.dom();
    let Some(&first) = found.first() else {
        return false;
    };
    if found.len() < 2 {
        return false;
    }
    let mut sorted = found.to_vec();
    sorted.sort_unstable();
    let holds = |item: u32| {
        let from = sorted.partition_point(|&element| element < item);
        sorted
            .get(from)
            .is_some_and(|&element| element < dom.end(item))
    };
    let mut item = dom.parent_element(first);
    while let Some(at) = item {
        let Some(parent) = dom.parent_element(at) else {
            break;
        };
        let items: Vec<u32> = likeness
            .of_kind(&likeness.kind_of(at), MOST_REFOUND)
            .into_iter()
            .filter(|&like| dom.parent_element(like) == Some(parent))
            .collect();
        let holding = items.iter().filter(|&&like| holds(like)).count();
        if holding >= 2 {
            return holding < items.len();
        }
        item = Some(parent);
    }
    false
}

/// How a selector fared on one page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seen {
    /// Found, on every item of the list it read, or not read as a list.
    All,
    /// Found on some items of its list and lacking on others.
    Some,
    /// Not found.
    None,
}

/// What one page adds to what is kept of a selector.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Learned {
    /// The trace of the element its selector found.
    pub trace: Option<ElementTrace>,
    /// The presence it showed for the first time.
    pub presence: Option<Presence>,
}

/// Whether a selector that found nothing on a page is read by its kept trace.
pub(crate) fn may_refind(kept: &KeptElement) -> bool {
    kept.trace.is_some() && kept.presence != Some(Presence::Optional)
}

/// The presence a page shows that was not kept before (`optional` stands over `missed`); none for
/// none.
fn presence_seen(before: Option<Presence>, seen: Seen) -> Option<Presence> {
    match (before, seen) {
        (Some(Presence::Optional), _) => None,
        (_, Seen::Some) | (Some(Presence::Missed), Seen::All) => Some(Presence::Optional),
        (None, Seen::None) => Some(Presence::Missed),
        _ => None,
    }
}

/// What one page adds to what is kept of a selector.
pub(crate) fn learned_of(kept: &KeptElement, found: Option<ElementTrace>, seen: Seen) -> Learned {
    Learned {
        trace: found,
        presence: presence_seen(kept.presence, seen),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/parsers/selected/reads.rs"]
mod tests;
