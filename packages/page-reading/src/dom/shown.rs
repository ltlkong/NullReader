//! What a page shows of its content: what `doc_markdown`'s one reading shows
//! ([`ParsedPage::shows`]), but the elements a reader reads no content of.

use doc_markdown::{Element, ParsedPage};
use scraper::ElementRef;

/// Elements the page may show whose content is no page data: a drawing, a drop-down's choices, a
/// formula. What never shows (a script, a style, an iframe with no frame) the reading leaves out
/// itself.
const NOT_CONTENT: &[&str] = &["svg", "select", "datalist", "math"];

/// Whether an element carries no page content, with everything inside it.
pub(crate) fn holds_no_content(el: ElementRef<'_>) -> bool {
    NOT_CONTENT.contains(&el.value().name())
}

/// Whether the page shows `element` as content.
pub fn shows(page: &ParsedPage, element: ElementRef<'_>) -> bool {
    page.shows(Element::from(element)) && !holds_no_content(element)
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

/// The elements under an element the page shows as content ([`shows`]), through what it shows, in
/// no order.
pub fn shown_below<'a>(
    page: &'a ParsedPage,
    element: ElementRef<'a>,
) -> impl Iterator<Item = ElementRef<'a>> {
    let mut left: Vec<ElementRef<'a>> = shown_children(page, element).collect();
    std::iter::from_fn(move || {
        let at = left.pop()?;
        left.extend(shown_children(page, at));
        Some(at)
    })
}

#[cfg(test)]
#[path = "../../tests/unit/dom/shown.rs"]
mod tests;
