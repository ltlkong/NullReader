//! What a page shows of its content.

use html_markdown::{Element, ParsedPage};
use scraper::ElementRef;

/// Elements whose content is never page data.
const SKIPPED_TAGS: &[&str] = &[
    "script", "style", "template", "svg", "noscript", "head", "iframe", "object", "embed",
    "canvas", "select", "datalist", "math",
];

/// Elements that carry no page content, together with everything inside them.
pub(crate) fn is_skipped(el: ElementRef<'_>) -> bool {
    SKIPPED_TAGS.contains(&el.value().name()) && !holds_frame(el)
}

/// Whether an element is an iframe that holds its frame's document, the page's content.
fn holds_frame(el: ElementRef<'_>) -> bool {
    el.value().name() == "iframe" && el.value().attr("srcdoc").is_some()
}

/// Whether the page shows `element` as content.
pub fn shows(page: &ParsedPage, element: ElementRef<'_>) -> bool {
    page.shows(Element::from(element)) && !is_skipped(element)
}

/// An element's children the page shows as content ([`shows`]).
pub fn shown_children<'a>(
    page: &'a ParsedPage,
    element: ElementRef<'a>,
) -> impl Iterator<Item = ElementRef<'a>> {
    element
        .children()
        .filter_map(ElementRef::wrap)
        .filter(move |child| shows(page, *child))
}

#[cfg(test)]
#[path = "../../tests/unit/dom/shown.rs"]
mod tests;
