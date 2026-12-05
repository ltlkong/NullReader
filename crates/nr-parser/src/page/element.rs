//! An element of a page the package parsed, as the page parts read it.

use html_markdown::{Element, ElementId, Selector};

use super::parts::PartSelector;

/// An element and the page parts' selectors.
#[derive(Clone, Copy)]
pub(crate) struct Viewed<'a> {
    pub element: Element<'a>,
    pub selectors: &'a [Selector],
}

impl<'a> Viewed<'a> {
    /// What tells the element from every other of its page.
    pub(crate) fn key(&self) -> ElementId {
        self.element.id()
    }

    /// Its tag, lower case for an HTML element.
    pub(crate) fn tag(&self) -> &'a str {
        self.element.tag()
    }

    pub(crate) fn attr(&self, name: &str) -> Option<&'a str> {
        self.element.attr(name)
    }

    /// The element it stands in; none for the page's root element.
    pub(crate) fn parent(&self) -> Option<Self> {
        self.element.parent().map(|element| Self {
            element,
            selectors: self.selectors,
        })
    }

    /// The elements it holds, in order.
    pub(crate) fn children(&self) -> impl Iterator<Item = Self> {
        let selectors = self.selectors;
        self.element
            .children()
            .map(move |element| Self { element, selectors })
    }

    /// The texts written directly in it, in order; none for what never shows text.
    pub(crate) fn own_texts(&self) -> impl Iterator<Item = &'a str> {
        self.element.own_texts()
    }

    /// The texts it holds at any depth, in order, but those of what never shows text.
    pub(crate) fn texts(&self) -> impl Iterator<Item = &'a str> {
        self.element.text()
    }

    /// Whether it may show text of the page.
    pub(crate) fn shows_text(&self) -> bool {
        self.element.shows_text()
    }

    /// Whether it matches the selector list at `selector`'s place.
    pub(crate) fn matches(&self, selector: PartSelector) -> bool {
        self.element.matches(&self.selectors[selector.index()])
    }
}
