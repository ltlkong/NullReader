//! An item read as a sequence of slots.

use crate::parsers::records::helpers::text::{alnum_count, collapse, expand_ellipsis};
use crate::parsers::records::outputs::records::shape::{FieldKind, Value};
use html_markdown::address::{image_address, link_address};
use page_reading::{Dom, INLINE_TAGS, SEED, bounded_text, direct_text, mix, visible_text};

/// Slots read per item; an item with more is a whole page section, and the alignment cost grows
/// with this.
pub(crate) const MAX_SLOTS_PER_ITEM: usize = 64;

/// Nesting below the item root that is still read.
const MAX_SLOT_DEPTH: usize = 32;

/// Letters/digits loose text (between child elements) needs to be a value.
const MIN_LOOSE_TEXT_ALNUM: usize = 4;

/// Longest text taken for a link that wraps a whole card.
const MAX_CARD_LINK_TEXT: usize = 150;

/// Images declaring a size this small are tracking pixels or spacers.
const MAX_PIXEL_SIZE: u32 = 2;

/// Controls: their labels ("Add to basket") repeat in every item and are not data.
const CONTROL_TAGS: &[&str] = &["button", "input", "textarea", "option"];

const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

/// Attributes holding the value of an element that shows no text.
const VALUE_ATTRIBUTES: &[&str] = &[
    "aria-label",
    "datetime",
    "data-rating",
    "data-score",
    "data-value",
];

/// Class words of rating widgets whose value is another class (`<p class="star-rating Three">`).
const RATING_WORDS: &[&str] = &["rating", "stars", "star"];

#[derive(Debug, Clone)]
pub(crate) struct Slot {
    pub key: u64,
    pub kind: FieldKind,
    pub node: usize,
    /// Root of the item member the slot is in (naming looks in between).
    pub member: usize,
    /// Inside a heading (a link there is the item's main link).
    pub in_heading: bool,
    /// One of several alike siblings inside the item (tag links).
    pub repeated: bool,
    pub value: Value,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    All,
    /// Inside a text block already taken whole: only links and images still become slots of their
    /// own.
    MediaOnly,
}

/// Distinguishes loose text from an element's own text slot at the same path.
const LOOSE_TEXT: u64 = 0x10;

pub(crate) fn item_slots(dom: &Dom<'_>, item: &[usize]) -> Vec<Slot> {
    let mut walker = Walker {
        dom,
        out: Vec::new(),
        member: item[0],
        in_heading: false,
    };
    for (m, &root) in item.iter().enumerate() {
        walker.member = root;
        walker.walk(root, mix(SEED, m as u64), Mode::All, 0);
    }
    walker.out
}

struct Walker<'d, 'a> {
    dom: &'d Dom<'a>,
    out: Vec<Slot>,
    member: usize,
    in_heading: bool,
}

impl Walker<'_, '_> {
    fn emit(&mut self, node: usize, path: u64, kind: FieldKind, variant: u64, value: Value) {
        if self.out.len() < MAX_SLOTS_PER_ITEM {
            let key = mix(mix(path, variant), kind as u64);
            let dom = self.dom;
            let label = dom.node(node).label;
            let repeated = dom.node(node).parent.is_some_and(|p| {
                node != self.member
                    && dom
                        .node(p)
                        .children
                        .iter()
                        .filter(|&&c| dom.node(c).label == label)
                        .count()
                        >= 2
            });
            let in_heading = self.in_heading;
            self.out.push(Slot {
                key,
                kind,
                node,
                member: self.member,
                in_heading,
                repeated,
                value,
            });
        }
    }

    fn children(&mut self, ix: usize, path: u64, mode: Mode, depth: usize) {
        for &c in &self.dom.node(ix).children {
            self.walk(c, path, mode, depth + 1);
        }
    }

    fn walk(&mut self, ix: usize, path: u64, mode: Mode, depth: usize) {
        if depth > MAX_SLOT_DEPTH || self.out.len() >= MAX_SLOTS_PER_ITEM {
            return;
        }
        let dom = self.dom;
        let node = dom.node(ix);
        let path = mix(path, u64::from(node.label));
        let (el, tag) = (node.el, node.tag);
        if CONTROL_TAGS.contains(&tag) {
            return;
        }
        if tag == "img" {
            if let Some(value) = image_value(dom, ix) {
                self.emit(ix, path, FieldKind::Image, 0, value);
            }
            return;
        }
        if tag == "a"
            && let Some(url) = el
                .attr("href")
                .and_then(|href| link_address(href, dom.base()))
                .map(String::from)
        {
            let complex = is_card_link(dom, ix);
            let text = if complex {
                card_link_text(dom, ix)
            } else {
                link_text(dom, ix)
            };
            // A textless card link still matters when it wraps the image;
            // one around an icon (a vote arrow) does not.
            let has_image = (ix + 1..node.end).any(|d| dom.node(d).tag == "img");
            if !text.is_empty() || has_image {
                self.emit(ix, path, FieldKind::Link, 0, Value::Link { text, url });
            }
            if complex {
                self.children(ix, path, mode, depth);
            }
            return;
        }
        if mode == Mode::MediaOnly {
            self.children(ix, path, mode, depth);
            return;
        }
        if HEADINGS.contains(&tag) {
            let text = heading_text(dom, ix);
            if !text.is_empty() {
                self.emit(ix, path, FieldKind::Title, 0, Value::Text(text));
            }
            let outer = std::mem::replace(&mut self.in_heading, true);
            self.children(ix, path, Mode::MediaOnly, depth);
            self.in_heading = outer;
            return;
        }
        if is_text_block(dom, ix) {
            let text = visible_text(dom.page(), el);
            // A block that is only a link plus punctuation (`(<a>site</a>)`) is the link, already a
            // slot of its own.
            let link_wrapper = non_link_text_len(dom, ix) < dom.node(ix).text_len
                && non_link_text_len(dom, ix) < MIN_LOOSE_TEXT_ALNUM;
            if !text.is_empty() && !link_wrapper {
                self.emit(ix, path, FieldKind::Text, 0, Value::Text(text));
            }
            self.children(ix, path, Mode::MediaOnly, depth);
            return;
        }
        if node.text_len == 0 {
            if let Some(text) = attribute_text(dom, ix) {
                self.emit(ix, path, FieldKind::Text, 0, Value::Text(text));
            }
        } else if own_text_len(dom, ix) > 0 {
            let loose = direct_text(el);
            // "Tags:" or "Price:" labels the next value; it is not one.
            if alnum_count(&loose) >= MIN_LOOSE_TEXT_ALNUM && !loose.ends_with(':') {
                self.emit(ix, path, FieldKind::Text, LOOSE_TEXT, Value::Text(loose));
            }
        }
        self.children(ix, path, mode, depth);
    }
}

/// Visible characters in `ix` outside links.
fn non_link_text_len(dom: &Dom<'_>, ix: usize) -> usize {
    let node = dom.node(ix);
    let mut in_links = 0;
    let mut d = ix + 1;
    while d < node.end {
        if dom.node(d).tag == "a" {
            in_links += dom.node(d).text_len;
            d = dom.node(d).end;
        } else {
            d += 1;
        }
    }
    node.text_len - in_links
}

/// Visible characters directly in `ix`, not in its children.
fn own_text_len(dom: &Dom<'_>, ix: usize) -> usize {
    let node = dom.node(ix);
    node.text_len
        - node
            .children
            .iter()
            .map(|&c| dom.node(c).text_len)
            .sum::<usize>()
}

/// An element whose text reads as one value: it has text of its own and its children only format
/// it.
fn is_text_block(dom: &Dom<'_>, ix: usize) -> bool {
    own_text_len(dom, ix) > 0
        && dom.node(ix).children.iter().all(|&c| {
            let child = dom.node(c);
            let formatting = INLINE_TAGS.contains(&child.tag) || matches!(child.tag, "br" | "img");
            let structural = child.tag == "time"
                || child.el.value().attr("itemprop").is_some()
                || (child.classed && !matches!(child.tag, "a" | "b" | "strong" | "i" | "em"));
            formatting && !structural
        })
}

/// A link wrapping a card rather than a phrase: its parts are read as slots of their own.
fn is_card_link(dom: &Dom<'_>, ix: usize) -> bool {
    let node = dom.node(ix);
    let below_blocks = (ix + 1..node.end).any(|d| {
        let tag = dom.node(d).tag;
        tag == "img" || tag == "picture" || !(INLINE_TAGS.contains(&tag) || tag == "br")
    });
    below_blocks
        || node
            .children
            .iter()
            .filter(|&&c| dom.node(c).classed)
            .count()
            >= 2
}

fn link_text(dom: &Dom<'_>, ix: usize) -> String {
    let e = dom.node(ix).el.value();
    let text = visible_text(dom.page(), dom.node(ix).el);
    if let Some(full) = expand_ellipsis(&text, e.attr("title")) {
        return full;
    }
    if text.is_empty() {
        return e
            .attr("aria-label")
            .or(e.attr("title"))
            .map_or_default(collapse);
    }
    text
}

fn card_link_text(dom: &Dom<'_>, ix: usize) -> String {
    let node = dom.node(ix);
    let e = node.el.value();
    if let Some(label) = e
        .attr("aria-label")
        .or(e.attr("title"))
        .map(collapse)
        .filter(|t| !t.is_empty())
    {
        return label;
    }
    let first = |tags: &[&str]| (ix + 1..node.end).find(|&d| tags.contains(&dom.node(d).tag));
    if let Some(h) = first(HEADINGS) {
        let text = heading_text(dom, h);
        if !text.is_empty() {
            return text;
        }
    }
    let text = bounded_text(dom.page(), node.el, MAX_CARD_LINK_TEXT);
    if !text.is_empty() {
        return text;
    }
    first(&["img"])
        .and_then(|i| dom.node(i).el.value().attr("alt"))
        .map_or_default(collapse)
}

/// Heading text; a shortened title is expanded from its link's `title`.
fn heading_text(dom: &Dom<'_>, ix: usize) -> String {
    let node = dom.node(ix);
    let text = visible_text(dom.page(), node.el);
    let link_title = (ix + 1..node.end)
        .find(|&d| dom.node(d).tag == "a")
        .and_then(|a| dom.node(a).el.value().attr("title"));
    expand_ellipsis(&text, link_title).unwrap_or(text)
}

pub(crate) fn image_value(dom: &Dom<'_>, ix: usize) -> Option<Value> {
    let e = dom.node(ix).el.value();
    let tiny = |attr: &str| {
        e.attr(attr)
            .and_then(|v| v.trim().trim_end_matches("px").parse::<u32>().ok())
            .is_some_and(|v| v <= MAX_PIXEL_SIZE)
    };
    if tiny("width") || tiny("height") {
        return None;
    }
    let url = image_address(e, dom.base())?.into();
    let alt = e.attr("alt").map(collapse).filter(|a| !a.is_empty());
    Some(Value::Image { url, alt })
}

/// Value of an element without visible text, from its attributes.
fn attribute_text(dom: &Dom<'_>, ix: usize) -> Option<String> {
    let e = dom.node(ix).el.value();
    if e.name() == "meta" {
        return e
            .attr("itemprop")
            .and(e.attr("content"))
            .map(collapse)
            .filter(|t| !t.is_empty());
    }
    if let Some(text) = VALUE_ATTRIBUTES
        .iter()
        .filter_map(|a| e.attr(a))
        .map(collapse)
        .find(|t| !t.is_empty())
    {
        return Some(text);
    }
    let classes: Vec<&str> = e
        .attr("class")
        .unwrap_or("")
        .split_ascii_whitespace()
        .collect();
    let is_rating = classes.iter().any(|c| {
        let c = c.to_ascii_lowercase();
        RATING_WORDS.iter().any(|w| c.contains(w))
    });
    if !is_rating {
        return None;
    }
    let rest: Vec<&str> = classes
        .into_iter()
        .filter(|c| {
            let c = c.to_ascii_lowercase();
            !RATING_WORDS.iter().any(|w| c.contains(w))
        })
        .collect();
    (!rest.is_empty()).then(|| rest.join(" "))
}

#[cfg(test)]
#[path = "../../../../../../tests/unit/parsers/records/outputs/records/fields/slots.rs"]
mod tests;
