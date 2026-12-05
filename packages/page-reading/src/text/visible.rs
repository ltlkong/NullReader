//! Visible text of an element, as a reader would see it.

use html_markdown::ParsedPage;
use scraper::{ElementRef, Node as HtmlNode};

use crate::dom::shown::shows;
use crate::text::{MAX_TEXT_CHARS, TextBuf};

/// Phrasing elements: their edges are not word boundaries.
pub const INLINE_TAGS: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "font", "i", "ins",
    "kbd", "mark", "q", "s", "samp", "small", "span", "strong", "sub", "sup", "time", "u", "var",
    "wbr",
];

/// An element of `page`, its text as a reader sees it, at most [`MAX_TEXT_CHARS`] characters.
pub fn visible_text(page: &ParsedPage, el: ElementRef<'_>) -> String {
    bounded_text(page, el, MAX_TEXT_CHARS)
}

/// An element of `page`, its text as a reader sees it, at most `limit` characters.
pub fn bounded_text(page: &ParsedPage, el: ElementRef<'_>, limit: usize) -> String {
    let mut buf = TextBuf::new(limit);
    // (node, closing): a block element is pushed again as its own closing marker so its end also
    // becomes a word boundary.
    let mut stack = vec![(*el, false)];
    while let Some((node, closing)) = stack.pop() {
        if buf.is_full() {
            break;
        }
        if closing {
            buf.space();
            continue;
        }
        match node.value() {
            HtmlNode::Text(t) => buf.push(t),
            HtmlNode::Element(e) => {
                let Some(child_el) = ElementRef::wrap(node) else {
                    continue;
                };
                if node != *el && !shows(page, child_el) {
                    continue;
                }
                if e.name() == "br" {
                    buf.space();
                    continue;
                }
                if !INLINE_TAGS.contains(&e.name()) {
                    buf.space();
                    stack.push((node, true));
                }
                let mut child = node.last_child();
                while let Some(c) = child {
                    stack.push((c, false));
                    child = c.prev_sibling();
                }
            }
            _ => {}
        }
    }
    buf.finish()
}

/// Text directly inside `el` (not in child elements), collapsed.
pub fn direct_text(el: ElementRef<'_>) -> String {
    let mut buf = TextBuf::new(MAX_TEXT_CHARS);
    for child in el.children() {
        match child.value() {
            HtmlNode::Text(t) => buf.push(t),
            _ => buf.space(),
        }
    }
    buf.finish()
}

#[cfg(test)]
#[path = "../../tests/unit/text/visible.rs"]
mod tests;
