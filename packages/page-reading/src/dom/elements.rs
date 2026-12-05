//! A page's elements as a reader walks them.

use html_markdown::{Element, ParsedPage};
use scraper::ElementRef;

const HTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

/// An element and the elements under it, in document order, but what a template keeps for later.
pub fn elements(root: ElementRef<'_>) -> impl Iterator<Item = ElementRef<'_>> {
    let mut left = vec![root];
    std::iter::from_fn(move || {
        let element = left.pop()?;
        if !is_kept_template(element) {
            left.extend(element.children().rev().filter_map(ElementRef::wrap));
        }
        Some(element)
    })
}

/// The elements the page shows ([`ParsedPage::shows`]), in document order.
pub fn shown_elements(page: &ParsedPage) -> impl Iterator<Item = ElementRef<'_>> {
    let root = page.html().root_element();
    let mut left: Vec<ElementRef<'_>> = Vec::new();
    if page.shows(Element::from(root)) {
        left.push(root);
    }
    std::iter::from_fn(move || {
        let element = left.pop()?;
        left.extend(
            element
                .children()
                .rev()
                .filter_map(ElementRef::wrap)
                .filter(|child| page.shows(Element::from(*child))),
        );
        Some(element)
    })
}

/// Whether an element is a template the page keeps for later: one that is no declarative shadow
/// root.
fn is_kept_template(element: ElementRef<'_>) -> bool {
    is_html(element)
        && element.value().name() == "template"
        && element.attr("shadowrootmode").is_none()
        && element.attr("shadowroot").is_none()
}

/// Whether an element is an HTML element.
pub fn is_html(element: ElementRef<'_>) -> bool {
    let namespace: &str = &element.value().name.ns;
    namespace == HTML_NAMESPACE
}

/// Whether an element is the HTML element `name`.
pub fn is_html_named(element: ElementRef<'_>, name: &str) -> bool {
    is_html(element) && element.value().name() == name
}

/// An element's `rel` tokens, lower case.
pub fn rel_of(element: ElementRef<'_>) -> Vec<String> {
    element
        .attr("rel")
        .unwrap_or("")
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}
