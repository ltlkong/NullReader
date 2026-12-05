//! Rows laid out by the page's own style (cascade/boxes.rs).

use std::rc::Rc;

use ego_tree::NodeRef;
use scraper::Node;

use super::elements::{
    Display, default_display, hidden_by_markup, html_tag, is_defined_by_html, never_shown,
};
use super::ids::{IdMap, IdSet};
use crate::cascade::{Cascade, Clear, Flow, PerLine, Side};
use crate::text::{collapsed, is_blank};

/// The most characters of words a line of things holds, all of them together, a space between each
/// two.
const LINE_CHARACTERS: i64 = 120;

/// The tags Markdown writes in a block form of their own.
fn is_own_block_form(tag: &str) -> bool {
    matches!(
        tag,
        "h1" | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "menu"
            | "table"
            | "pre"
            | "blockquote"
            | "hr"
            | "dl"
            | "form"
            | "fieldset"
    )
}

/// A sentence's end with more words after it: a column of prose, no thing in a line.
fn sentence_goes_on(words: &str) -> bool {
    let chars: Vec<char> = words.chars().collect();
    chars.iter().enumerate().any(|(at, &c)| {
        let rest = &chars[at + 1..];
        match c {
            '.' | '!' | '?' => {
                let blanks = rest.iter().take_while(|&&c| c.is_whitespace()).count();
                blanks > 0 && rest.get(blanks).is_some_and(|c| c.is_alphabetic())
            }
            '\u{3002}' | '\u{FF01}' | '\u{FF1F}' => {
                let blanks = rest.iter().take_while(|&&c| c.is_whitespace()).count();
                rest.get(blanks).is_some_and(|c| c.is_alphabetic())
            }
            _ => false,
        }
    })
}

/// What is read of the rows a page's style lays out, kept by box: the page does not change.
#[derive(Default)]
pub(super) struct Rows<'a> {
    items: IdMap<Rc<[NodeRef<'a, Node>]>>,
    fitting: IdMap<IdSet>,
}

/// Whether an element shows by its markup and the page's own style.
fn shows(cascade: &Cascade, node: NodeRef<'_, Node>) -> bool {
    node.value().as_element().is_some_and(|element| {
        !never_shown(element)
            && !hidden_by_markup(html_tag(element), element)
            && !cascade.hides(node.id())
    })
}

/// The nearest element around `element` with a box of its own.
fn box_parent_of<'a>(cascade: &Cascade, element: NodeRef<'a, Node>) -> Option<NodeRef<'a, Node>> {
    element
        .ancestors()
        .filter(|up| up.value().is_element())
        .find(|up| !cascade.layout(up.id()).boxless)
}

impl<'a> Rows<'a> {
    /// Whether the element is a thing in the line of a row its page's own style lays out.
    pub(super) fn is_row_item(&mut self, cascade: &Cascade, element: NodeRef<'a, Node>) -> bool {
        let Some(own) = element.value().as_element() else {
            return false;
        };
        let tag = html_tag(own);
        if is_own_block_form(tag) {
            return false;
        }
        let parent_tag = element
            .parent()
            .and_then(|parent| parent.value().as_element().map(html_tag));
        if tag == "li" && parent_tag == Some("ol") {
            return false;
        }
        let Some(row) = box_parent_of(cascade, element) else {
            return false;
        };
        if !self.lays_in_row(cascade, row, element) {
            return false;
        }
        self.fitting_items_of(cascade, row).contains(&element.id()) && is_one_line(cascade, element)
    }

    /// Whether a box sets `element`, one of its items, beside the others, read to fail safe.
    fn lays_in_row(
        &mut self,
        cascade: &Cascade,
        row: NodeRef<'a, Node>,
        element: NodeRef<'a, Node>,
    ) -> bool {
        let layout = cascade.layout(row.id());
        let fills = |item: &NodeRef<'_, Node>| cascade.layout(item.id()).fills_line;
        if layout.per_line.is_some() {
            let items = self.items_of(cascade, row);
            if layout.wraps_items && items.iter().any(fills) {
                return false;
            }
            return !items
                .iter()
                .any(|item| cascade.layout(item.id()).places_itself);
        }
        if cascade.layout(element.id()).float.is_none() {
            return false;
        }
        let items = self.items_of(cascade, row);
        let floating: Vec<_> = items
            .iter()
            .filter(|item| cascade.layout(item.id()).float.is_some())
            .collect();
        floating.len() > 1
            && !floating
                .iter()
                .any(|item| fills(item) || cascade.layout(item.id()).clear.is_some())
    }

    /// The items of a box whose line of things is one line's worth.
    fn fitting_items_of(&mut self, cascade: &Cascade, row: NodeRef<'a, Node>) -> &IdSet {
        if !self.fitting.contains_key(&row.id()) {
            let items = self.items_of(cascade, row);
            let size = match cascade.layout(row.id()).per_line {
                Some(PerLine::Columns(count)) => count.max(1) as usize,
                _ => items.len().max(1),
            };
            let mut fitting = IdSet::default();
            for line in items.chunks(size) {
                let mut left = LINE_CHARACTERS + 1;
                for &item in line {
                    left -= characters_of(cascade, item, left) + 1;
                }
                if left >= 0 {
                    fitting.extend(line.iter().map(NodeRef::id));
                }
            }
            self.fitting.insert(row.id(), fitting);
        }
        &self.fitting[&row.id()]
    }

    /// A box's items: its shown children, a boxless one's items in its place.
    fn items_of(&mut self, cascade: &Cascade, row: NodeRef<'a, Node>) -> Rc<[NodeRef<'a, Node>]> {
        if let Some(known) = self.items.get(&row.id()) {
            return Rc::clone(known);
        }
        let mut items = Vec::new();
        let mut left: Vec<NodeRef<'a, Node>> = row.children().rev().collect();
        while let Some(child) = left.pop() {
            if !shows(cascade, child) {
                continue;
            }
            if cascade.layout(child.id()).boxless {
                left.extend(child.children().rev());
            } else {
                items.push(child);
            }
        }
        let items: Rc<[NodeRef<'a, Node>]> = items.into();
        self.items.insert(row.id(), Rc::clone(&items));
        items
    }

    /// Whether an element in a row starts a line of its own there.
    pub(super) fn starts_line(
        &mut self,
        cascade: &Cascade,
        element: NodeRef<'a, Node>,
        inline: impl Fn(NodeRef<'a, Node>) -> bool,
    ) -> bool {
        let Some(row) = box_parent_of(cascade, element) else {
            return false;
        };
        let Some(PerLine::Columns(per_line)) = cascade.layout(row.id()).per_line else {
            return false;
        };
        let per_line = per_line as usize;
        let items = self.items_of(cascade, row);
        let Some(at) = items.iter().position(|item| *item == element) else {
            return false;
        };
        if at == 0 || at % per_line != 0 {
            return false;
        }
        if !inline(element) || !inline(items[at - 1]) {
            return false;
        }
        holds_content(cascade, element)
            && items[at - per_line..at]
                .iter()
                .any(|&item| holds_content(cascade, item))
    }
}

/// How many characters of words the element shows, white space collapsed, counted up to `most`
/// (more stops the count).
fn characters_of(cascade: &Cascade, element: NodeRef<'_, Node>, most: i64) -> i64 {
    let mut count = 0i64;
    let mut left = vec![element];
    while let Some(next) = left.pop() {
        if count > most {
            break;
        }
        for child in next.children() {
            match child.value() {
                Node::Text(text) => count += collapsed(&text.text).chars().count() as i64,
                Node::Element(_) if shows(cascade, child) => left.push(child),
                _ => {}
            }
        }
    }
    count
}

/// Whether an element is or holds shown words, an image or a field.
pub(super) fn holds_content(cascade: &Cascade, element: NodeRef<'_, Node>) -> bool {
    let mut left = vec![element];
    while let Some(node) = left.pop() {
        match node.value() {
            Node::Text(text) => {
                if text.text.chars().any(|c| !is_blank(c)) {
                    return true;
                }
            }
            Node::Element(inner) if shows(cascade, node) => {
                if matches!(html_tag(inner), "img" | "input" | "select" | "textarea") {
                    return true;
                }
                left.extend(node.children());
            }
            _ => {}
        }
    }
    false
}

/// Whether what an element shows is one thing's line.
pub(super) fn is_one_line(cascade: &Cascade, element: NodeRef<'_, Node>) -> bool {
    let mut words: Option<&str> = None;
    let mut seen = false;
    let mut broken = false;
    let mut left: Vec<(NodeRef<'_, Node>, bool)> =
        element.children().rev().map(|node| (node, false)).collect();
    while let Some((node, leaving)) = left.pop() {
        let inner = match node.value() {
            Node::Text(text) => {
                if text.text.chars().all(is_blank) {
                    continue;
                }
                if broken || words.is_some() {
                    return false;
                }
                words = Some(&text.text);
                seen = true;
                continue;
            }
            Node::Element(inner) if shows(cascade, node) => inner,
            _ => continue,
        };
        let tag = html_tag(inner);
        if is_own_block_form(tag) {
            return false;
        }
        // A block's edge, going in or coming out, or a line break, ends the line the words so far
        // stand in.
        if seen && (tag == "br" || breaks_line_by_own_style(cascade, node, tag)) {
            broken = true;
        }
        if leaving {
            continue;
        }
        if tag == "img" {
            if broken {
                return false;
            }
            seen = true;
            continue;
        }
        left.push((node, true));
        left.extend(node.children().rev().map(|child| (child, false)));
    }
    words.is_none_or(|words| {
        (collapsed(words).chars().count() as i64) <= LINE_CHARACTERS && !sentence_goes_on(words)
    })
}

/// Whether an element breaks the line it stands in by its own style alone.
fn breaks_line_by_own_style(cascade: &Cascade, node: NodeRef<'_, Node>, tag: &str) -> bool {
    let layout = cascade.layout(node.id());
    if layout.boxless {
        return false;
    }
    if let Some(flow) = layout.flow {
        return flow == Flow::Block;
    }
    default_display(tag) == Display::Block || !is_defined_by_html(tag)
}

/// The left-to-right drawn order of a box's children where it differs from source order, for
/// floated columns.
pub(super) fn drawn_order<'a>(
    cascade: &Cascade,
    parent: NodeRef<'a, Node>,
) -> Option<Vec<NodeRef<'a, Node>>> {
    let children: Vec<NodeRef<'a, Node>> = parent.children().collect();
    let float_of = |at: usize| {
        children
            .get(at)
            .filter(|child| shows(cascade, **child))
            .and_then(|child| cascade.layout(child.id()).float)
    };
    if !(0..children.len()).any(|at| float_of(at) == Some(Side::Right))
        || writes_right_to_left(parent)
    {
        return None;
    }
    let shows_nothing = |at: usize| match children[at].value() {
        Node::Text(text) => text.text.chars().all(is_blank),
        Node::Element(_) => !shows(cascade, children[at]) || !holds_content(cascade, children[at]),
        _ => true,
    };
    let clears_right = |at: usize| {
        shows(cascade, children[at])
            && matches!(
                cascade.layout(children[at].id()).clear,
                Some(Clear::Both | Clear::Side(Side::Right))
            )
    };
    let mut order: Vec<usize> = (0..children.len()).collect();
    let mut at = 0;
    while at < children.len() {
        if float_of(at) != Some(Side::Right) {
            at += 1;
            continue;
        }
        let mut next = at;
        while next < children.len() && (float_of(next) == Some(Side::Right) || shows_nothing(next))
        {
            next += 1;
        }
        if float_of(next) != Some(Side::Left) {
            at = next.max(at + 1);
            continue;
        }
        let mut end = next;
        while end < children.len() && !clears_right(end) {
            end += 1;
        }
        let run: Vec<usize> = order[at..end].to_vec();
        let (right, others): (Vec<usize>, Vec<usize>) = run
            .into_iter()
            .partition(|&index| float_of(index) == Some(Side::Right));
        order.splice(at..end, others.into_iter().chain(right.into_iter().rev()));
        at = end.max(at + 1);
    }
    order
        .iter()
        .enumerate()
        .any(|(at, &index)| at != index)
        .then(|| order.into_iter().map(|index| children[index]).collect())
}

/// Whether an element is written right to left: the nearest `dir` attribute on it or above it is
/// `rtl`.
fn writes_right_to_left(element: NodeRef<'_, Node>) -> bool {
    std::iter::once(element)
        .chain(element.ancestors())
        .find_map(|up| {
            let dir = up
                .value()
                .as_element()?
                .attr("dir")?
                .trim()
                .to_ascii_lowercase();
            match dir.as_str() {
                "rtl" => Some(true),
                "ltr" => Some(false),
                _ => None,
            }
        })
        .unwrap_or(false)
}
