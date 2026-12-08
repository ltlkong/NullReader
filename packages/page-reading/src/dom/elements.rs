//! A page's elements as a reader walks them.

use doc_markdown::{Element, ParsedPage};
use scraper::ElementRef;

use crate::tables::role_of;

const HTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

/// HTML's headings, by their tags.
const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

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

/// Whether the page declares `link`, a `<link>`: it stands in its head, or in what the page shows of
/// its body.
pub fn is_declared_link(page: &ParsedPage, link: ElementRef<'_>) -> bool {
    link.parent()
        .and_then(ElementRef::wrap)
        .is_some_and(|parent| is_html_named(parent, "head") || page.shows(Element::from(parent)))
}

/// An element's attribute `name` as written, trimmed; none for none or an empty one.
pub fn filled(element: ElementRef<'_>, name: &str) -> Option<String> {
    element
        .attr(name)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// The size an element's attribute `name` (`width`, `height`) declares, px, as the HTML Standard
/// reads a dimension: its leading digits, a fraction dropped; none for none or a percentage.
pub fn declared_dimension(element: ElementRef<'_>, name: &str) -> Option<u64> {
    let written = element.attr(name)?.trim();
    let whole = written.bytes().take_while(u8::is_ascii_digit).count();
    let mut rest = &written[whole..];
    if let Some(after) = rest.strip_prefix('.') {
        rest = after.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    if whole == 0 || rest.starts_with('%') {
        return None;
    }
    written[..whole].parse().ok()
}

/// Whether an element is a heading: HTML's `h1` to `h6`, or one its role names so.
pub fn is_heading(element: ElementRef<'_>) -> bool {
    (is_html(element) && HEADINGS.contains(&element.value().name()))
        || role_of(element) == "heading"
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

#[cfg(test)]
#[path = "../../tests/unit/dom/elements.rs"]
mod tests;
