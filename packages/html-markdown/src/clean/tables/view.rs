//! The page as the readers of tables see it, from its markup and the reading's facts.

use ego_tree::NodeRef;
use scraper::Node;
use scraper::node::Element;

use crate::read::elements::html_tag;
use crate::read::{IdMap, Reading, State};
use crate::text::{holds_words, is_blank};

/// The most characters of a line read: the longest any reader of tables asks for.
pub(super) const LINE_MOST: usize = 120;

/// What is kept of the elements asked of.
#[derive(Default)]
pub(super) struct View {
    content: IdMap<bool>,
    /// The words each shows on one line, white space collapsed, its spaces at its ends kept.
    line: IdMap<Option<String>>,
    lines: IdMap<usize>,
}

/// An element's child elements.
pub(super) fn child_elements(
    node: NodeRef<'_, Node>,
) -> impl Iterator<Item = (NodeRef<'_, Node>, &Element)> {
    node.children()
        .filter_map(|child| child.value().as_element().map(|element| (child, element)))
}

/// Whether the page draws an element (what the caller leaves out among it).
pub(super) fn drawn(reading: &Reading<'_>, node: NodeRef<'_, Node>) -> bool {
    reading.shown(node)
}

/// Whether an element is shown and written: drawn, and not left out by the caller.
pub(super) fn written(reading: &Reading<'_>, node: NodeRef<'_, Node>) -> bool {
    reading
        .facts(node)
        .is_some_and(|facts| facts.state == State::Shown)
}

/// Whether an element holds words of its own: a text child that shows any.
pub(super) fn own_words(reading: &Reading<'_>, node: NodeRef<'_, Node>) -> bool {
    node.children().any(|child| {
        matches!(child.value(), Node::Text(text) if holds_words(&text.text))
            && reading.text_shown(child)
    })
}

/// Whether an element is a field a visitor fills.
fn is_field(element: &Element) -> bool {
    matches!(html_tag(element), "input" | "select" | "textarea")
}

impl View {
    /// Whether a drawn element holds content: words, an image or a field, its own or a drawn
    /// child's.
    pub(super) fn holds_content(&mut self, reading: &Reading<'_>, node: NodeRef<'_, Node>) -> bool {
        if !drawn(reading, node) {
            return false;
        }
        let mut left = vec![(node, false)];
        while let Some((at, children_known)) = left.pop() {
            if self.content.contains_key(&at.id()) {
                continue;
            }
            let element = at.value().as_element().expect("an element");
            if !children_known {
                if html_tag(element) == "img" || is_field(element) || own_words(reading, at) {
                    self.content.insert(at.id(), true);
                    continue;
                }
                left.push((at, true));
                for (child, _) in child_elements(at) {
                    if drawn(reading, child) && !self.content.contains_key(&child.id()) {
                        left.push((child, false));
                    }
                }
                continue;
            }
            let holds = child_elements(at)
                .any(|(child, _)| drawn(reading, child) && self.content[&child.id()]);
            self.content.insert(at.id(), holds);
        }
        self.content[&node.id()]
    }

    /// The words a drawn element shows on one line, white space collapsed and trimmed.
    pub(super) fn words_up_to(
        &mut self,
        reading: &Reading<'_>,
        node: NodeRef<'_, Node>,
        most: usize,
    ) -> Option<&str> {
        debug_assert!(most <= LINE_MOST);
        if !drawn(reading, node) {
            return Some("");
        }
        let mut left = vec![(node, false)];
        while let Some((at, children_known)) = left.pop() {
            if self.line.contains_key(&at.id()) {
                continue;
            }
            if !children_known {
                left.push((at, true));
                for (child, element) in child_elements(at) {
                    if drawn(reading, child)
                        && html_tag(element) != "br"
                        && !self.line.contains_key(&child.id())
                    {
                        left.push((child, false));
                    }
                }
                continue;
            }
            let line = self.line_of(reading, at);
            self.line.insert(at.id(), line);
        }
        self.line[&node.id()]
            .as_deref()
            .map(|line| line.trim_matches(' '))
            .filter(|line| line.chars().count() <= most)
    }

    /// An element's line from its children's, each known.
    fn line_of(&self, reading: &Reading<'_>, node: NodeRef<'_, Node>) -> Option<String> {
        let mut line = String::new();
        let push = |line: &mut String, words: &str| {
            for c in words.chars() {
                if is_blank(c) {
                    if !line.ends_with(' ') {
                        line.push(' ');
                    }
                } else {
                    line.push(c);
                }
            }
        };
        for child in node.children() {
            match child.value() {
                Node::Text(text) if reading.text_shown(child) => push(&mut line, &text.text),
                Node::Element(element) => {
                    if !drawn(reading, child) {
                        continue;
                    }
                    if html_tag(element) == "br" {
                        return None;
                    }
                    let inner = self.line[&child.id()].as_deref()?;
                    // A block, or a box its style draws in the line (an item of a flex row).
                    let apart = reading
                        .facts(child)
                        .is_some_and(|facts| !facts.inline || facts.boxed);
                    if apart {
                        push(&mut line, " ");
                    }
                    push(&mut line, inner);
                    if apart {
                        push(&mut line, " ");
                    }
                }
                _ => {}
            }
            if line.trim_matches(' ').chars().count() > LINE_MOST {
                return None;
            }
        }
        Some(line)
    }

    /// How many lines of text a drawn element's content makes, as a table's cell writes it.
    pub(super) fn lines_in(&mut self, reading: &Reading<'_>, node: NodeRef<'_, Node>) -> usize {
        let mut left = vec![(node, false)];
        while let Some((at, children_known)) = left.pop() {
            if self.lines.contains_key(&at.id()) {
                continue;
            }
            if !children_known {
                left.push((at, true));
                for (child, _) in child_elements(at) {
                    let block = reading.facts(child).is_some_and(|facts| !facts.inline);
                    if drawn(reading, child)
                        && block
                        && self.holds_content(reading, child)
                        && !self.lines.contains_key(&child.id())
                    {
                        left.push((child, false));
                    }
                }
                continue;
            }
            let mut lines = 0;
            let mut in_run = false;
            for child in at.children() {
                match child.value() {
                    Node::Text(text) => {
                        if holds_words(&text.text) && reading.text_shown(child) && !in_run {
                            lines += 1;
                            in_run = true;
                        }
                    }
                    Node::Element(_) if drawn(reading, child) => {
                        let content = self.holds_content(reading, child);
                        let block = reading.facts(child).is_some_and(|facts| !facts.inline);
                        if block {
                            if content {
                                lines += self.lines[&child.id()].max(1);
                            }
                            in_run = false;
                        } else if content && !in_run {
                            lines += 1;
                            in_run = true;
                        }
                    }
                    _ => {}
                }
            }
            self.lines.insert(at.id(), lines);
        }
        self.lines[&node.id()]
    }
}
