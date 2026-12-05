//! What the markup shows of a page's form controls as the page was parsed, before a visitor touched
//! any.

use ego_tree::{NodeId, NodeRef};
use scraper::Node;
use scraper::node::Element;

use super::IdMap;
use super::elements::html_tag;

/// What an element is to the drop-down it is in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DropDown {
    /// It is in no closed drop-down.
    Outside,
    /// An option a closed drop-down does not draw: not on the page.
    Undrawn,
    /// The option a closed drop-down selects, or its group: drawn within the select's line.
    Drawn,
}

/// The options the closed drop-downs of a page select, found once a select.
#[derive(Default)]
pub(crate) struct Forms {
    /// A closed drop-down's selected option (none: it selects none), by the select.
    selected: IdMap<Option<NodeId>>,
}

impl Forms {
    /// What an element is to the closed drop-down it is in.
    pub(crate) fn drop_down(&mut self, node: NodeRef<'_, Node>) -> DropDown {
        let Some(element) = node.value().as_element() else {
            return DropDown::Outside;
        };
        match html_tag(element) {
            "optgroup" => match node.parent() {
                Some(select) if is_closed_drop_down(select) => DropDown::Drawn,
                _ => DropDown::Outside,
            },
            "option" => match select_of(node) {
                Some(select) if is_closed_drop_down(select) => {
                    let selected = *self
                        .selected
                        .entry(select.id())
                        .or_insert_with(|| selected_of(select));
                    if selected == Some(node.id()) {
                        DropDown::Drawn
                    } else {
                        DropDown::Undrawn
                    }
                }
                _ => DropDown::Outside,
            },
            _ => DropDown::Outside,
        }
    }
}

/// Whether a closed drop-down stands right after its own label, only white space between.
pub(crate) fn follows_its_label(select: NodeRef<'_, Node>) -> bool {
    let Some(parent) = select.parent() else {
        return false;
    };
    if !is_closed_drop_down(select) {
        return false;
    }
    let id = select
        .value()
        .as_element()
        .and_then(|select| select.attr("id"));
    let before = select.prev_siblings().find(|node| match node.value() {
        Node::Element(_) => true,
        Node::Text(text) => !text.trim().is_empty(),
        _ => false,
    });
    let Some(before) = before else {
        return false;
    };
    if let Some(label) = html_element(parent, "label") {
        return before.value().is_text()
            && (label.attr("for").is_none() || label.attr("for") == id);
    }
    html_element(before, "label").is_some_and(|label| id.is_some() && label.attr("for") == id)
}

fn html_element<'a>(node: NodeRef<'a, Node>, tag: &str) -> Option<&'a Element> {
    node.value()
        .as_element()
        .filter(|element| html_tag(element) == tag)
}

/// The select whose list of options holds an option: its parent, or its group's.
fn select_of(option: NodeRef<'_, Node>) -> Option<NodeRef<'_, Node>> {
    let parent = option.parent()?;
    if html_element(parent, "select").is_some() {
        return Some(parent);
    }
    html_element(parent, "optgroup")?;
    let grandparent = parent.parent()?;
    html_element(grandparent, "select").map(|_| grandparent)
}

/// Whether a node is a select drawn as a closed drop-down: without `multiple` and of display size
/// 1.
fn is_closed_drop_down(node: NodeRef<'_, Node>) -> bool {
    html_element(node, "select")
        .is_some_and(|select| select.attr("multiple").is_none() && display_size(select) == 1)
}

/// A select's display size: its `size` when a number above 0, else 4 with `multiple`, else 1.
fn display_size(select: &Element) -> u64 {
    let size = select.attr("size").map_or(0, |size| {
        let digits: String = size
            .trim_start_matches(['\t', '\n', '\x0C', '\r', ' '])
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().unwrap_or(0)
    });
    match size {
        0 if select.attr("multiple").is_some() => 4,
        0 => 1,
        size => size,
    }
}

/// A select's list of options: its option children and its optgroup children's.
fn options_of(select: NodeRef<'_, Node>) -> impl Iterator<Item = NodeRef<'_, Node>> {
    select.children().flat_map(|child| {
        let own = html_element(child, "option").map(|_| child);
        let grouped = html_element(child, "optgroup")
            .into_iter()
            .flat_map(move |_| {
                child
                    .children()
                    .filter(|o| html_element(*o, "option").is_some())
            });
        own.into_iter().chain(grouped)
    })
}

/// Whether an option is disabled: by its own `disabled` or its group's.
fn is_disabled(option: NodeRef<'_, Node>) -> bool {
    let own = html_element(option, "option").is_some_and(|o| o.attr("disabled").is_some());
    own || option
        .parent()
        .and_then(|group| html_element(group, "optgroup"))
        .is_some_and(|group| group.attr("disabled").is_some())
}

/// The option a closed drop-down selects as the page was parsed.
fn selected_of(select: NodeRef<'_, Node>) -> Option<NodeId> {
    let marked = options_of(select)
        .filter(|option| {
            html_element(*option, "option").is_some_and(|o| o.attr("selected").is_some())
        })
        .last();
    marked
        .or_else(|| options_of(select).find(|option| !is_disabled(*option)))
        .map(|option| option.id())
}

#[cfg(test)]
#[path = "../../tests/unit/read/forms.rs"]
mod tests;
