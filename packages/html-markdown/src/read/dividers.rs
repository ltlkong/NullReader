//! Dividers drawn between two things in a line: a wordless box whose own style paints a thin line.

use ego_tree::NodeRef;
use scraper::Node;

use super::Reading;
use super::elements::html_tag;
use crate::cascade::Length;
use crate::text::is_blank;

/// The widest a drawn divider is, CSS px: a line, not a box.
const DIVIDER_MOST_PX: f32 = 2.0;

/// What shows nearest an element on one side.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Beside {
    /// A thing in its line: an element in the line holding no block.
    Thing,
    /// A block.
    Block,
    /// Words in text.
    Words,
    /// Nothing.
    None,
}

/// A side of an element.
#[derive(Clone, Copy)]
enum Side {
    Before,
    After,
}

impl<'a> Reading<'a> {
    /// Whether a shown element is a divider the page draws in a line between two things (see the
    /// module's comment).
    pub(crate) fn is_drawn_divider(&self, element: NodeRef<'a, Node>) -> bool {
        let Some(facts) = self.facts(element) else {
            return false;
        };
        if !facts.inline || !facts.boxed || self.holds_content(element) {
            return false;
        }
        let Some(painted) = self.cascade.painted(element.id()) else {
            return false;
        };
        let Length::Px(width) = painted.width else {
            return false;
        };
        width > 0.0
            && width <= DIVIDER_MOST_PX
            && painted.height != Length::Px(0.0)
            && self.stands_between_things(element)
    }

    /// Whether what an element shows nothing of stands between two things of one line (see the
    /// module's comment).
    fn stands_between_things(&self, element: NodeRef<'a, Node>) -> bool {
        let mut at = element;
        let mut before = self.shown_beside(at, Side::Before);
        let mut after = self.shown_beside(at, Side::After);
        // Seen from outside, a parent holding words on a side of the element is the thing on that
        // side.
        let outside = |kind: Beside| {
            if kind == Beside::Words {
                Beside::Thing
            } else {
                kind
            }
        };
        while before == Beside::None || after == Beside::None {
            let Some(parent) = at
                .parent()
                .filter(|parent| self.facts(*parent).is_some_and(|facts| facts.inline))
            else {
                return false;
            };
            before = if before == Beside::None {
                self.shown_beside(parent, Side::Before)
            } else {
                outside(before)
            };
            after = if after == Beside::None {
                self.shown_beside(parent, Side::After)
            } else {
                outside(after)
            };
            at = parent;
        }
        before == Beside::Thing && after == Beside::Thing
    }

    /// What shows nearest a node on a side among its siblings.
    fn shown_beside(&self, node: NodeRef<'a, Node>, side: Side) -> Beside {
        let mut sibling = match side {
            Side::Before => node.prev_sibling(),
            Side::After => node.next_sibling(),
        };
        while let Some(at) = sibling {
            match at.value() {
                Node::Text(text) if text.text.chars().any(|c| !is_blank(c)) => {
                    return Beside::Words;
                }
                Node::Element(_) if self.shown(at) && self.holds_content(at) => {
                    return if self.is_thing_in_line(at) {
                        Beside::Thing
                    } else {
                        Beside::Block
                    };
                }
                _ => {}
            }
            sibling = match side {
                Side::Before => at.prev_sibling(),
                Side::After => at.next_sibling(),
            };
        }
        Beside::None
    }

    /// Whether a shown element is a thing in its line: it runs in the line and holds no shown
    /// block.
    fn is_thing_in_line(&self, element: NodeRef<'a, Node>) -> bool {
        self.facts(element).is_some_and(|facts| facts.inline) && !self.holds_block(element)
    }

    /// Whether an element holds a shown block.
    fn holds_block(&self, element: NodeRef<'a, Node>) -> bool {
        element.children().any(|child| {
            self.shown(child)
                && (self.facts(child).is_some_and(|facts| !facts.inline) || self.holds_block(child))
        })
    }

    /// Whether an element shows words or an image.
    fn holds_content(&self, element: NodeRef<'a, Node>) -> bool {
        let mut left = vec![element];
        while let Some(node) = left.pop() {
            match node.value() {
                Node::Text(text) => {
                    if text.text.chars().any(|c| !is_blank(c)) && self.text_shown(node) {
                        return true;
                    }
                }
                Node::Element(inner) if self.shown(node) => {
                    if html_tag(inner) == "img" {
                        return true;
                    }
                    left.extend(node.children());
                }
                _ => {}
            }
        }
        false
    }
}

#[cfg(test)]
#[path = "../../tests/unit/read/dividers.rs"]
mod tests;
