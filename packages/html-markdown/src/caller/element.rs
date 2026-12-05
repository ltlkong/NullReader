//! The caller's view of an element of the page.

use std::fmt;

use ego_tree::{NodeId, NodeRef};
use scraper::{ElementRef, Node};

use super::{Chosen, Selector};
use crate::read::elements::never_shown;

/// An element of the page, as the caller sees it.
#[derive(Clone, Copy)]
pub struct Element<'a> {
    node: ElementRef<'a>,
}

impl<'a> Element<'a> {
    /// The view of a node that is an element.
    pub(crate) fn new(node: NodeRef<'a, Node>) -> Self {
        Self {
            node: ElementRef::wrap(node).expect("an element"),
        }
    }

    /// Which element of the page it is: the same for every view of the same element during one
    /// conversion.
    pub fn id(&self) -> ElementId {
        ElementId(self.node.id())
    }

    /// Its node in the parsed page.
    pub(crate) fn node(&self) -> NodeRef<'a, Node> {
        *self.node
    }

    /// Its tag: its local name, lower-case for an HTML element.
    pub fn tag(&self) -> &'a str {
        self.node.value().name()
    }

    /// The value of an attribute; none when it has no such attribute.
    pub fn attr(&self, name: &str) -> Option<&'a str> {
        self.node.attr(name)
    }

    /// Its attributes, names and values.
    pub fn attrs(&self) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.node.value().attrs()
    }

    /// The element it stands in; none for the page's root element.
    pub fn parent(&self) -> Option<Element<'a>> {
        self.node
            .parent()
            .and_then(ElementRef::wrap)
            .map(|node| Self { node })
    }

    /// The elements it holds, in order.
    pub fn children(&self) -> impl Iterator<Item = Element<'a>> + 'a {
        self.node
            .children()
            .filter_map(ElementRef::wrap)
            .map(|node| Self { node })
    }

    /// The texts it holds at any depth, as written and in order; not those of what never shows
    /// text.
    pub fn text(&self) -> Text<'a> {
        Text {
            root: *self.node,
            next: self.node.first_child(),
        }
    }

    /// The texts written directly in it, in order; none for what never shows text.
    pub fn own_texts(&self) -> impl Iterator<Item = &'a str> + 'a {
        let shows = self.shows_text();
        self.node
            .children()
            .filter(move |_| shows)
            .filter_map(|child| match child.value() {
                Node::Text(text) => Some(&*text.text),
                _ => None,
            })
    }

    /// Whether it may show text of the page.
    pub fn shows_text(&self) -> bool {
        !never_shown(self.node.value())
    }

    /// Whether it matches a selector.
    pub fn matches(&self, selector: &Selector) -> bool {
        selector.matches(&self.node)
    }

    /// Whether one of the `chosen` selectors matches it.
    pub fn matches_any(&self, chosen: &Chosen<'_>) -> bool {
        chosen.matches(*self.node)
    }
}

impl<'a> From<ElementRef<'a>> for Element<'a> {
    /// The view of an element of a page the caller parsed itself, to ask of as the conversion asks
    /// ([`crate::LeaveOut`]).
    fn from(node: ElementRef<'a>) -> Self {
        Self { node }
    }
}

impl fmt::Debug for Element<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Element")
            .field("tag", &self.tag())
            .finish_non_exhaustive()
    }
}

/// Which element of the page an [`Element`] is ([`Element::id`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ElementId(NodeId);

/// The texts an element holds ([`Element::text`]).
#[derive(Debug, Clone)]
pub struct Text<'a> {
    root: NodeRef<'a, Node>,
    next: Option<NodeRef<'a, Node>>,
}

impl<'a> Text<'a> {
    /// The node after `node` in document order under the root, past what never shows text.
    fn following(&self, node: NodeRef<'a, Node>) -> Option<NodeRef<'a, Node>> {
        if let Node::Element(element) = node.value()
            && !never_shown(element)
            && let Some(child) = node.first_child()
        {
            return Some(child);
        }
        let mut at = node;
        loop {
            if at == self.root {
                return None;
            }
            if let Some(sibling) = at.next_sibling() {
                return Some(sibling);
            }
            at = at.parent()?;
        }
    }
}

impl<'a> Iterator for Text<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        loop {
            let node = self.next?;
            self.next = self.following(node);
            if let Node::Text(text) = node.value() {
                return Some(&text.text);
            }
        }
    }
}
