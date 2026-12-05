//! The label of a field one types in, standing alone.

use ego_tree::NodeRef;
use scraper::Node;

use super::Builder;
use super::tree::{Id, Kind, NONE};
use crate::read::elements::html_tag;

/// The most characters of a label read as one naming a field alone.
const FIELD_LABEL_MOST_CHARACTERS: usize = 40;

impl Builder<'_, '_> {
    /// Whether a form or a label shows only the label of an empty field one types in.
    pub(super) fn labels_empty_field_alone(&self, element: NodeRef<'_, Node>, id: Id) -> bool {
        let Some(own) = element.value().as_element() else {
            return false;
        };
        let tag = html_tag(own);
        if !matches!(tag, "form" | "label") {
            return false;
        }
        let Some(words) = self.tree.words_within(id, FIELD_LABEL_MOST_CHARACTERS) else {
            return false;
        };
        if words.is_empty() || holds_link(&self.tree, id) {
            return false;
        }
        if tag == "form" {
            return words.ends_with(':') && element.descendants().any(is_text_entry);
        }
        match (own.attr("for"), element.parent()) {
            (Some(named), Some(parent)) => parent.descendants().any(|field| {
                is_text_entry(field)
                    && field
                        .value()
                        .as_element()
                        .is_some_and(|field| field.attr("id") == Some(named))
            }),
            _ => element.descendants().any(is_text_entry),
        }
    }
}

/// Whether a cleaned node holds a link, at any depth.
fn holds_link(tree: &super::tree::Tree<'_>, id: Id) -> bool {
    let mut left = vec![id];
    while let Some(node) = left.pop() {
        if matches!(tree.kind(node), Kind::Link(_) | Kind::LinkLine(_)) {
            return true;
        }
        let mut child = tree.get(node).first;
        while child != NONE {
            left.push(child);
            child = tree.get(child).next;
        }
    }
    false
}

/// Whether an element is a field one types words in that holds none.
fn is_text_entry(node: NodeRef<'_, Node>) -> bool {
    let Some(element) = node.value().as_element() else {
        return false;
    };
    match html_tag(element) {
        "textarea" => node.children().all(|child| {
            child
                .value()
                .as_text()
                .is_some_and(|text| text.trim().is_empty())
        }),
        "input" => {
            let kind = element
                .attr("type")
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            matches!(
                kind.as_str(),
                "" | "text" | "search" | "email" | "password" | "tel" | "url" | "number"
            ) && element.attr("value").unwrap_or("").trim().is_empty()
        }
        _ => false,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/clean/fields.rs"]
mod tests;
