//! Declarative shadow roots drawn where their host stands.

use ego_tree::{NodeId, NodeRef, Tree};
use scraper::Node;
use scraper::node::Element;
use std::collections::{HashMap, HashSet};

use super::elements::html_tag;
use super::names::is_kept_from_readers;

/// Whether an element is a declarative shadow root.
pub(crate) fn is_shadow_root(element: &Element) -> bool {
    html_tag(element) == "template"
        && (element.attr("shadowrootmode").is_some() || element.attr("shadowroot").is_some())
}

/// The page's tree with each declarative shadow root drawn in its host, a root nested in another's
/// tree or among its host's children too.
pub(crate) fn draw_shadow_roots(tree: &mut Tree<Node>) {
    let hosts: Vec<(NodeId, NodeId)> = tree
        .root()
        .descendants()
        .filter(|node| node.value().is_element())
        .filter_map(|node| {
            let template = node
                .children()
                .find(|child| child.value().as_element().is_some_and(is_shadow_root))?;
            Some((node.id(), template.id()))
        })
        .collect();
    // From the last: a host within another is drawn first.
    for (host, template) in hosts.into_iter().rev() {
        let Some(drawing) = drawing(tree, host, template) else {
            continue;
        };
        for (slot, drawn) in drawing.slots {
            replace(tree, slot, drawn);
        }
        for child in drawing.left_out {
            if let Some(mut child) = tree.get_mut(child) {
                child.detach();
            }
        }
        let Some(content) = tree.get(drawing.content) else {
            continue;
        };
        let content = content.children().map(|child| child.id()).collect();
        replace(tree, template, content);
    }
}

/// What a host draws, read before it is drawn.
struct Drawing {
    /// The fragment that holds its shadow root's content.
    content: NodeId,
    /// The slots of its shadow tree, in tree order, each with what it draws.
    slots: Vec<(NodeId, Vec<NodeId>)>,
    /// Its own children no slot takes.
    left_out: Vec<NodeId>,
}

/// What the host draws of its shadow root `template` and its own children.
fn drawing(tree: &Tree<Node>, host: NodeId, template: NodeId) -> Option<Drawing> {
    // The parse holds a template's content in a fragment, its one child.
    let content = tree
        .get(template)?
        .first_child()
        .filter(|child| matches!(child.value(), Node::Fragment))?;
    let slots = slots_in(content);
    let mut assigned: Vec<Vec<NodeId>> = vec![Vec::new(); slots.len()];
    let mut left_out = Vec::new();
    for child in tree.get(host)?.children() {
        if child.id() == template {
            continue;
        }
        let name = match child.value() {
            Node::Element(element) => Some(element.attr("slot").unwrap_or("")),
            Node::Text(_) => Some(""),
            _ => None,
        };
        match name.and_then(|name| slots.iter().position(|&(_, slot)| slot == name)) {
            Some(slot) => assigned[slot].push(child.id()),
            None => left_out.push(child.id()),
        }
    }
    restore_tab_panels(tree, host, &mut assigned, &mut left_out);
    let slots = slots
        .into_iter()
        .zip(assigned)
        .map(|((slot, _), assigned)| {
            let drawn = if assigned.is_empty() {
                slot.children().map(|child| child.id()).collect()
            } else {
                assigned
            };
            (slot.id(), drawn)
        })
        .collect();
    Some(Drawing {
        content: content.id(),
        slots,
        left_out,
    })
}

/// An inactive panel can have no slot until its tab is selected. Keep it with the active panel
/// when both panels are controlled by tabs this host distributes.
fn restore_tab_panels(
    tree: &Tree<Node>,
    host: NodeId,
    assigned: &mut [Vec<NodeId>],
    left_out: &mut Vec<NodeId>,
) {
    let element = |id| tree.get(id).and_then(|node| node.value().as_element());
    let panel = |id| {
        element(id)
            .filter(|elem| elem.attr("role") == Some("tabpanel"))
            .and_then(|elem| elem.attr("id"))
    };
    if !left_out.iter().any(|&id| panel(id).is_some()) {
        return;
    }
    let controls: HashSet<_> = assigned
        .iter()
        .flatten()
        .filter_map(|&id| element(id))
        .filter(|elem| {
            elem.attr("role") == Some("tab")
                && elem.attr("aria-disabled") != Some("true")
                && elem.attr("disabled").is_none()
                && elem.attr("hidden").is_none()
                && !is_kept_from_readers(elem)
        })
        .filter_map(|elem| elem.attr("aria-controls"))
        .flat_map(str::split_ascii_whitespace)
        .collect();
    let mut outlets = assigned.iter_mut().filter(|nodes| {
        nodes
            .iter()
            .any(|&id| panel(id).is_some_and(|id| controls.contains(&id)))
    });
    let Some(outlet) = outlets.next() else { return };
    if outlets.next().is_some() {
        return;
    }
    let count = outlet.len();
    left_out.retain(|&id| {
        if panel(id).is_some_and(|id| controls.contains(&id)) {
            outlet.push(id);
            false
        } else {
            true
        }
    });
    if outlet.len() != count {
        let original: HashMap<_, _> = tree
            .get(host)
            .into_iter()
            .flat_map(|node| node.children())
            .enumerate()
            .map(|(at, node)| (node.id(), at))
            .collect();
        outlet.sort_by_key(|id| original.get(id).copied());
    }
}

/// The slots of a shadow tree, in tree order, each with its name.
fn slots_in<'a>(content: NodeRef<'a, Node>) -> Vec<(NodeRef<'a, Node>, &'a str)> {
    let mut slots = Vec::new();
    let mut left: Vec<NodeRef<'a, Node>> = content.children().rev().collect();
    while let Some(node) = left.pop() {
        let Some(element) = node.value().as_element() else {
            continue;
        };
        match html_tag(element) {
            "template" => continue,
            "slot" => slots.push((node, element.attr("name").unwrap_or(""))),
            _ => {}
        }
        left.extend(node.children().rev());
    }
    slots
}

/// `node` replaced among its parent's children by the nodes `with`, in their order.
fn replace(tree: &mut Tree<Node>, node: NodeId, with: Vec<NodeId>) {
    let Some(mut at) = tree.get_mut(node) else {
        return;
    };
    for id in with {
        at.insert_id_before(id);
    }
    at.detach();
}

#[cfg(test)]
#[path = "../../tests/unit/read/shadow.rs"]
mod tests;
