//! Side-by-side controls separated.

use ego_tree::NodeRef;
use scraper::Node;
use scraper::node::Element;

use crate::read::elements::is_control;
use crate::read::follows_its_label;
use crate::text::{holds_words, is_blank};
use crate::tree::{Id, Kind, NONE, ROOT, Tree};

/// What parts two controls side by side on a line: the mark pages draw between such items
/// themselves.
pub(super) const BETWEEN_CONTROLS: &str = " \u{b7} ";

/// Whether an element of `tag` is a control of its own (see the module's comment).
pub(super) fn is_own_control(node: NodeRef<'_, Node>, element: &Element, tag: &str) -> bool {
    !has_markdown_form(tag)
        && is_control(tag, element.attr("role"))
        && tag != "label"
        && !(tag == "select" && follows_its_label(node))
}

/// The tags Markdown writes in a form of their own.
fn has_markdown_form(tag: &str) -> bool {
    matches!(
        tag,
        "h1" | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "strong"
            | "b"
            | "em"
            | "i"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "th"
            | "td"
            | "sup"
            | "sub"
            | "p"
            | "li"
            | "a"
            | "img"
            | "br"
            | "hr"
            | "code"
            | "pre"
            | "blockquote"
            | "del"
            | "s"
    )
}

/// The cleaned page with the controls each line holds side by side parted.
pub(super) fn parted(tree: &mut Tree<'_>) {
    let mut order = Vec::new();
    let mut left = vec![ROOT];
    while let Some(id) = left.pop() {
        order.push(id);
        let mut child = tree.get(id).first;
        while child != NONE {
            if !tree.get(child).control {
                left.push(child);
            }
            child = tree.get(child).next;
        }
    }
    for &id in order.iter().rev() {
        let children = tree.children(id);
        if children.len() < 2 {
            continue;
        }
        let mut parted = Vec::with_capacity(children.len());
        let mut marked = false;
        let mut line = Vec::new();
        for child in children {
            let node = tree.get(child);
            if node.kind.is_block() || node.holds.block || matches!(node.kind, Kind::Break) {
                marked |= part_line(tree, &line, &mut parted);
                line.clear();
                parted.push(child);
            } else {
                line.push(child);
            }
        }
        marked |= part_line(tree, &line, &mut parted);
        if marked {
            tree.set_children(id, &parted);
        }
    }
}

/// A line's nodes put after `parted`.
fn part_line(tree: &mut Tree<'_>, line: &[Id], parted: &mut Vec<Id>) -> bool {
    if !is_row_of_things(tree, line) {
        parted.extend_from_slice(line);
        return false;
    }
    let mut marked = false;
    let mut last = None;
    let mut gap_start = parted.len();
    for &node in line {
        if !tree.shows_words(node) {
            parted.push(node);
            continue;
        }
        if let Some(last) = last
            && parted[gap_start..]
                .iter()
                .all(|&gap| is_white_space(tree, gap))
            && parts_controls(tree, last, node)
        {
            parted.truncate(gap_start);
            parted.push(tree.make(Kind::Words(BETWEEN_CONTROLS.to_string())));
            marked = true;
        }
        last = Some(node);
        parted.push(node);
        gap_start = parted.len();
    }
    marked
}

/// Whether nodes hold their words in elements alone: no text holding words stands among them.
fn is_row_of_things(tree: &Tree<'_>, nodes: &[Id]) -> bool {
    nodes.iter().all(|&id| match tree.kind(id) {
        Kind::Text(text) => !holds_words(text),
        Kind::Words(words) => !holds_words(words),
        _ => true,
    })
}

/// Whether a node is white space.
fn is_white_space(tree: &Tree<'_>, id: Id) -> bool {
    let node = tree.get(id);
    match &node.kind {
        Kind::Space => true,
        Kind::Text(text) => !text.is_empty() && text.chars().all(is_blank),
        Kind::Words(words) => !words.is_empty() && words.chars().all(is_blank),
        Kind::Span => !node.control && node.first != NONE && !node.holds.words,
        _ => false,
    }
}

/// Whether a mark belongs between two nodes side by side: a control beside a control or a link.
fn parts_controls(tree: &Tree<'_>, before: Id, after: Id) -> bool {
    let holds_block = |id: Id| {
        let node = tree.get(id);
        node.kind.is_block() || node.holds.block
    };
    if holds_block(before) || holds_block(after) {
        return false;
    }
    let (Some(left), Some(right)) = (
        edge_of(tree, before, End::Last),
        edge_of(tree, after, End::First),
    ) else {
        return false;
    };
    let control = |id: Id| tree.get(id).control;
    let link = |id: Id| matches!(tree.kind(id), Kind::Link(_));
    (control(left) && (control(right) || link(right))) || (link(left) && control(right))
}

/// Which end of a run of nodes.
#[derive(Clone, Copy)]
enum End {
    First,
    Last,
}

/// The element that starts or ends a node.
fn edge_of(tree: &Tree<'_>, id: Id, end: End) -> Option<Id> {
    let mut at = id;
    loop {
        let node = tree.get(at);
        match node.kind {
            Kind::Text(_) | Kind::Words(_) | Kind::Space => return None,
            Kind::Span if !node.control => {}
            _ => return Some(at),
        }
        let children = tree.children(at);
        if !is_row_of_things(tree, &children) {
            return None;
        }
        let mut holding = children
            .into_iter()
            .filter(|&child| tree.shows_words(child));
        at = match end {
            End::First => holding.next()?,
            End::Last => holding.next_back()?,
        };
    }
}

#[cfg(test)]
#[path = "../../tests/unit/clean/controls.rs"]
mod tests;
