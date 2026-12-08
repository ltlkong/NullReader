//! Pagination as a row of page controls, even when the page's CSS is absent.

use ego_tree::NodeRef;
use scraper::Node;

use super::elements::{html_tag, is_navigation, written_text_up_to};
use super::{Reading, State};
use crate::text::collapsed;

impl<'a> Reading<'a> {
    /// A navigation region with ordered page numbers and a current-page or directional signal.
    /// Reject mixed navigation such as a menu or a breadcrumb trail.
    pub(crate) fn is_pagination(&self, navigation: NodeRef<'a, Node>) -> bool {
        let Some(own) = navigation.value().as_element() else {
            return false;
        };
        if !is_navigation(own) {
            return false;
        }
        let mut left = Vec::new();
        let mut node = self.first_drawn_child(navigation);
        let mut numbers: Vec<u32> = Vec::new();
        let mut links = 0;
        let mut signal = false;
        let mut visited = 0;
        while let Some(at) = node {
            visited += 1;
            if visited > 512 {
                return false;
            }
            node = self.next_drawn_sibling(at).or_else(|| left.pop());
            match at.value() {
                Node::Text(text) if self.text_shown(at) => {
                    let text = text.text.trim();
                    if let Some(value) = number(text) {
                        numbers.push(value);
                    } else if !matches!(text, "" | "…" | "...") {
                        return false;
                    }
                }
                Node::Element(element)
                    if self
                        .facts(at)
                        .is_some_and(|facts| facts.state == State::Shown) =>
                {
                    let tag = html_tag(element);
                    let linked = tag == "a" && element.attr("href").is_some();
                    let current = matches!(element.attr("aria-current"), Some("page" | "true"));
                    let action = linked
                        || tag == "button"
                        || matches!(element.attr("role"), Some("button" | "link"));
                    if current || action {
                        let label = collapsed(&written_text_up_to(at, Some(32)));
                        if let Some(value) = number(&label) {
                            numbers.push(value);
                            links += usize::from(linked);
                            signal |= current;
                            continue;
                        }
                        let direction = element.attr("rel").is_some_and(|rel| {
                            rel.split_ascii_whitespace()
                                .any(|part| matches!(part, "prev" | "next"))
                        });
                        signal |= direction;
                        if !direction && !direction_label(&label) {
                            return false;
                        }
                    } else if !self.is_decorative_separator(at) {
                        if !matches!(
                            tag,
                            "div" | "span" | "ul" | "ol" | "li" | "i" | "strong" | "b"
                        ) {
                            return false;
                        }
                        if let Some(child) = self.first_drawn_child(at) {
                            left.extend(node);
                            node = Some(child);
                        }
                    }
                }
                _ => {}
            }
        }
        signal
            && links >= 2
            && numbers.windows(2).all(|pair| pair[0] < pair[1])
            && numbers
                .windows(2)
                .any(|pair| pair[0].checked_add(1) == Some(pair[1]))
    }
}

fn number(label: &str) -> Option<u32> {
    if label.len() > 6 || !label.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    label.parse().ok()
}

fn direction_label(label: &str) -> bool {
    matches!(
        label.to_ascii_lowercase().as_str(),
        "" | "previous"
            | "prev"
            | "next"
            | "first"
            | "last"
            | "…"
            | "..."
            | "‹"
            | "›"
            | "«"
            | "»"
            | "←"
            | "→"
            | "<"
            | ">"
    )
}
