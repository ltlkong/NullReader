//! Names hidden from sight for screen readers.

use ego_tree::NodeRef;
use scraper::Node;
use scraper::node::Element;

use super::Reading;
use super::elements::{html_tag, is_control, never_shown, written_text};
use super::rows::holds_content;
use crate::cascade::Cascade;
use crate::text::collapsed;

/// The roles of live regions: what they hold is announced as it changes (`Copied`), and names
/// nothing.
const LIVE_ROLES: [&str; 5] = ["status", "alert", "log", "marquee", "timer"];

impl<'a> Reading<'a> {
    /// The words an element clipped away shows as the name of the icon it is in (see the module's
    /// comment), white space collapsed.
    pub(crate) fn icon_name(&mut self, element: NodeRef<'a, Node>) -> Option<String> {
        if !self.cascade.clipped_away(element.id()) || !self.is_clipped_name(element) {
            return None;
        }
        let parent = element
            .parent()
            .filter(|parent| parent.value().is_element())?;
        if !self.is_icon(parent) {
            return None;
        }
        let name = collapsed(&written_text(element));
        (!name.is_empty()).then_some(name)
    }

    /// Whether an element is an icon with a name (see the module's comment).
    fn is_icon(&mut self, element: NodeRef<'a, Node>) -> bool {
        if let Some(&known) = self.icons.get(&element.id()) {
            return known;
        }
        let icon = self.reads_as_icon(element);
        self.icons.insert(element.id(), icon);
        icon
    }

    fn reads_as_icon(&self, element: NodeRef<'a, Node>) -> bool {
        let Some(own) = element.value().as_element() else {
            return false;
        };
        if html_tag(own) == "img" || never_shown(own) || !self.shown(element) {
            return false;
        }
        if holds_content(self.cascade, element) {
            return false;
        }
        !self.clipped_name_of(element).is_empty()
            && !self.covers_content(element)
            && !names_control(self.cascade, element)
    }

    /// Whether an element that shows no content is drawn over content it does not hold.
    pub(super) fn covers_content(&self, element: NodeRef<'a, Node>) -> bool {
        self.cascade.layout(element.id()).covers
            && element
                .parent()
                .is_some_and(|parent| holds_content(self.cascade, parent))
    }

    /// The words an element holds clipped away for screen readers (its shown parts read on), each
    /// part's apart, white space collapsed.
    pub(super) fn clipped_name_of(&self, element: NodeRef<'a, Node>) -> String {
        let mut words = String::new();
        let mut left: Vec<NodeRef<'a, Node>> = element.children().rev().collect();
        while let Some(node) = left.pop() {
            let Some(inner) = node.value().as_element() else {
                continue;
            };
            if self.shown(node) {
                if !never_shown(inner) {
                    left.extend(node.children().rev());
                }
            } else if self.is_clipped_name(node) {
                words.push(' ');
                words.push_str(&written_text(node));
            }
        }
        collapsed(&words)
    }

    /// Whether an element is a part of a name, text for screen readers.
    fn is_clipped_name(&self, element: NodeRef<'a, Node>) -> bool {
        let Some(own) = element.value().as_element() else {
            return false;
        };
        self.cascade.clipped_away(element.id())
            && !never_shown(own)
            && !is_kept_from_readers(own)
            && !element.descendants().any(|inner| {
                inner.value().as_element().is_some_and(|inner| {
                    matches!(html_tag(inner), "a" | "button") || is_live_region(inner)
                })
            })
    }
}

/// The name an element is read out by, in the accessible name's order.
pub(crate) fn own_name(element: &Element, content: &str) -> Option<String> {
    [
        element.attr("aria-label"),
        Some(content),
        element.attr("title"),
    ]
    .into_iter()
    .flatten()
    .map(collapsed)
    .find(|name| !name.is_empty())
}

/// Whether an icon's words name a control.
fn names_control(cascade: &Cascade, element: NodeRef<'_, Node>) -> bool {
    for up in std::iter::once(element).chain(element.ancestors()) {
        let Some(own) = up.value().as_element() else {
            continue;
        };
        let tag = html_tag(own);
        if is_control(tag, own.attr("role")) {
            return true;
        }
        let link = (tag == "a" && own.attr("href").is_some()) || own.attr("role") == Some("link");
        if link && !holds_content(cascade, up) {
            return true;
        }
        if is_kept_from_readers(own) {
            return false;
        }
    }
    false
}

/// Whether an element is kept from screen readers (`aria-hidden="true"`).
pub(super) fn is_kept_from_readers(element: &Element) -> bool {
    element
        .attr("aria-hidden")
        .is_some_and(|hidden| hidden.trim().eq_ignore_ascii_case("true"))
}

/// Whether an element is a live region.
fn is_live_region(element: &Element) -> bool {
    element
        .attr("role")
        .is_some_and(|role| LIVE_ROLES.contains(&role))
        || element
            .attr("aria-live")
            .is_some_and(|live| matches!(live.trim(), "polite" | "assertive"))
}

#[cfg(test)]
#[path = "../../tests/unit/read/names.rs"]
mod tests;
