//! The text a page shows under an element, in lines as a reader sees them.

use html_markdown::ParsedPage;
use scraper::{ElementRef, Node};

use page_reading::{collapsed, shows};

/// Elements that stand on lines of their own: blocks, list items, rows and cells.
const LINE_ENDS: &[&str] = &[
    "article",
    "aside",
    "footer",
    "header",
    "main",
    "nav",
    "section",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "menu",
    "li",
    "p",
    "pre",
    "blockquote",
    "div",
    "form",
    "fieldset",
    "figure",
    "figcaption",
    "dl",
    "dt",
    "dd",
    "table",
    "caption",
    "tr",
    "th",
    "td",
];

/// The text under `root`, an element of `page`, in lines (see the module's comment).
pub(crate) fn lines(
    page: &ParsedPage,
    root: ElementRef<'_>,
    instead: &mut dyn FnMut(ElementRef<'_>) -> bool,
) -> String {
    let mut written = String::new();
    // (node, closing): an element standing on its own lines is met again as its own end.
    let mut left: Vec<_> = root.children().map(|node| (node, false)).collect();
    left.reverse();
    while let Some((node, closing)) = left.pop() {
        if closing {
            written.push('\n');
            continue;
        }
        match node.value() {
            Node::Text(text) => {
                written.extend(
                    text.chars()
                        .map(|c| if c.is_whitespace() { ' ' } else { c }),
                );
            }
            Node::Element(element) => {
                let Some(inner) = ElementRef::wrap(node) else {
                    continue;
                };
                if !shows(page, inner) {
                    continue;
                }
                if instead(inner) || element.name() == "br" {
                    written.push('\n');
                    continue;
                }
                if LINE_ENDS.contains(&element.name()) {
                    written.push('\n');
                    left.push((node, true));
                }
                let first = left.len();
                left.extend(node.children().map(|child| (child, false)));
                left[first..].reverse();
            }
            _ => {}
        }
    }
    written
        .split('\n')
        .map(|line| collapsed([line]))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The text under `root`, an element of `page`, on one line: its lines joined by a space.
pub(crate) fn line_of(page: &ParsedPage, root: ElementRef<'_>) -> String {
    lines(page, root, &mut |_| false).replace('\n', " ")
}
