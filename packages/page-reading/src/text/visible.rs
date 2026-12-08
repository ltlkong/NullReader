//! The text an element shows, as a reader sees it: the one walk every reading of a page's text
//! takes.

use doc_markdown::ParsedPage;
use scraper::{ElementRef, Node as HtmlNode};

use crate::dom::shown::shows;
use crate::text::{Breaks, MAX_TEXT_CHARS, Written};

/// Phrasing elements: their edges are not word boundaries. Every other element stands on lines of
/// its own.
pub const INLINE_TAGS: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "font", "i", "ins",
    "kbd", "mark", "q", "s", "samp", "small", "span", "strong", "sub", "sup", "time", "u", "var",
    "wbr",
];

/// What the walk takes of an element under the one it reads, which the page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Take {
    /// Its text, as of every element.
    Text,
    /// Nothing: it and all it holds are left out.
    Nothing,
    /// A line end in its place: what it holds is read apart.
    LineEnd,
}

/// An element of `page`, its text as a reader sees it, on one line, at most [`MAX_TEXT_CHARS`]
/// characters.
pub fn visible_text(page: &ParsedPage, el: ElementRef<'_>) -> String {
    bounded_text(page, el, MAX_TEXT_CHARS)
}

/// An element of `page`, its text as a reader sees it, on one line, at most `limit` characters.
pub fn bounded_text(page: &ParsedPage, el: ElementRef<'_>, limit: usize) -> String {
    shown_text(page, el, limit, &mut |_| Take::Text)
}

/// The text `root`, an element of `page`, shows, on one line, at most `limit` characters; `take`
/// says what is taken of each element under it the page shows.
pub fn shown_text(
    page: &ParsedPage,
    root: ElementRef<'_>,
    limit: usize,
    take: &mut dyn FnMut(ElementRef<'_>) -> Take,
) -> String {
    let mut written = Written::new(limit, Breaks::Spaces);
    walk(page, root, &mut written, take);
    written.finish()
}

/// The text `root`, an element of `page`, shows, in lines as a reader sees them: an element that is
/// no phrasing ([`INLINE_TAGS`]) and a `<br>` end a line, no line is blank; `take` says what is
/// taken of each element under it the page shows.
pub fn shown_lines(
    page: &ParsedPage,
    root: ElementRef<'_>,
    take: &mut dyn FnMut(ElementRef<'_>) -> Take,
) -> String {
    let mut written = Written::new(usize::MAX, Breaks::Lines);
    walk(page, root, &mut written, take);
    written.finish()
}

/// `root`'s text written into `written`, until it is full.
fn walk(
    page: &ParsedPage,
    root: ElementRef<'_>,
    written: &mut Written,
    take: &mut dyn FnMut(ElementRef<'_>) -> Take,
) {
    // (node, closing): an element on lines of its own is met again as its own end.
    let mut left: Vec<_> = root.children().rev().map(|node| (node, false)).collect();
    while let Some((node, closing)) = left.pop() {
        if written.is_full() {
            break;
        }
        if closing {
            written.line_end();
            continue;
        }
        match node.value() {
            HtmlNode::Text(text) => written.push(text),
            HtmlNode::Element(element) => {
                let Some(inner) = ElementRef::wrap(node) else {
                    continue;
                };
                if !shows(page, inner) {
                    continue;
                }
                match take(inner) {
                    Take::Nothing => continue,
                    Take::LineEnd => {
                        written.line_end();
                        continue;
                    }
                    Take::Text => {}
                }
                if element.name() == "br" {
                    written.line_end();
                    continue;
                }
                if !INLINE_TAGS.contains(&element.name()) {
                    written.line_end();
                    left.push((node, true));
                }
                left.extend(node.children().rev().map(|child| (child, false)));
            }
            _ => {}
        }
    }
}

/// Text directly inside `el` (not in child elements), collapsed.
pub fn direct_text(el: ElementRef<'_>) -> String {
    let mut written = Written::new(MAX_TEXT_CHARS, Breaks::Spaces);
    for child in el.children() {
        match child.value() {
            HtmlNode::Text(t) => written.push(t),
            _ => written.space(),
        }
    }
    written.finish()
}

#[cfg(test)]
#[path = "../../tests/unit/text/visible.rs"]
mod tests;
