//! Code blocks: a `<pre>` as fenced code with its markup's language, its overlay controls (Copy
//! buttons) moved to a line before it, and inner blocks ending their lines.

mod language;
mod viewers;

use std::sync::LazyLock;

use ego_tree::NodeRef;
use regex::Regex;
use scraper::Node;

use super::Builder;
use super::controls::BETWEEN_CONTROLS;
use crate::read::elements::{html_tag, is_control, written_text, written_text_up_to};
use crate::read::{Reading, State};
use crate::text::{collapsed, without_icons};
use crate::tree::Kind;
use language::language_of_pre;
pub(super) use viewers::CodeViewers;

/// How many `"key":` list items a shown sibling of a raw `<pre>` needs to be a tree of its
/// document, not a page's ordinary list.
const TREE_KEY_ITEMS: usize = 3;

/// How many characters of a list item are read to tell a tree's row.
const TREE_ITEM_CHARACTERS: usize = 80;

/// A tree's row: a `"key":` label.
static TREE_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^"[^"]+"\s*:"#).expect("a pattern"));

impl<'a> Builder<'_, 'a> {
    /// A `<pre>` as a code block, its controls a line before it.
    pub(super) fn code_block(&mut self, pre: NodeRef<'a, Node>) {
        fn push(code: &mut String, text: &str, line_end: &mut bool) {
            if text.is_empty() {
                return;
            }
            if std::mem::take(line_end) && !text.starts_with('\n') {
                code.push('\n');
            }
            code.push_str(text);
        }

        let mut code = String::new();
        let mut controls = Vec::new();
        // An element laid out as a block ends its line where no line break follows it, nor one ends
        // the code.
        let mut line_end = false;
        let mut left: Vec<(NodeRef<'a, Node>, bool)> =
            pre.children().rev().map(|child| (child, false)).collect();
        while let Some((node, leaving)) = left.pop() {
            if leaving {
                line_end = !code.ends_with('\n');
                continue;
            }
            match node.value() {
                Node::Text(text) if self.reading.text_shown(node) => {
                    let words = without_icons(&text.text);
                    push(
                        &mut code,
                        words.as_deref().unwrap_or(&text.text),
                        &mut line_end,
                    );
                }
                Node::Element(element) => {
                    let Some(facts) = self.reading.facts(node) else {
                        continue;
                    };
                    if facts.state != State::Shown {
                        continue;
                    }
                    let tag = html_tag(element);
                    if is_control(tag, element.attr("role")) {
                        let words = collapsed(&shown_text(self.reading, node));
                        if !words.is_empty() {
                            controls.push(words);
                        }
                        continue;
                    }
                    if tag == "br" {
                        push(&mut code, "\n", &mut line_end);
                        continue;
                    }
                    if !facts.inline {
                        left.push((node, true));
                    }
                    left.extend(node.children().rev().map(|child| (child, false)));
                }
                _ => {}
            }
        }
        code.truncate(code.trim_end_matches('\n').len());
        if !controls.is_empty() {
            let line = self.tree.append(self.current, Kind::Block);
            self.tree
                .append(line, Kind::Words(controls.join(BETWEEN_CONTROLS)));
            self.tree.update_holds(line);
        }
        let language = language_of_pre(pre);
        let block = self
            .tree
            .append(self.current, Kind::Code { code, language });
        self.tree.update_holds(block);
    }
}

impl<'a> Builder<'_, 'a> {
    /// The code a page draws line by line in an element, or a textarea of code.
    pub(super) fn viewer_block(&mut self, element: NodeRef<'a, Node>) {
        let Some((code, language)) = self.viewers.take(element) else {
            return;
        };
        let block = self
            .tree
            .append(self.current, Kind::Code { code, language });
        self.tree.update_holds(block);
    }
}

impl<'a> Builder<'_, 'a> {
    /// The raw code an element's children hold beside a tree of it (see the module's comment).
    pub(super) fn raw_code_alternate(
        &self,
        parent: NodeRef<'a, Node>,
    ) -> Option<NodeRef<'a, Node>> {
        let hidden_pre = |child: &NodeRef<'a, Node>| {
            child
                .value()
                .as_element()
                .is_some_and(|element| html_tag(element) == "pre")
                && !self.reading.shown(*child)
        };
        if !parent.children().any(|child| hidden_pre(&child)) {
            return None;
        }
        let mut raws = parent
            .children()
            .filter(|child| hidden_pre(child) && is_json_document(&written_text(*child)));
        let raw = raws.next()?;
        if raws.next().is_some() {
            return None;
        }
        parent
            .children()
            .any(|child| child != raw && self.reading.shown(child) && self.is_code_tree(child))
            .then_some(raw)
    }

    /// Whether an element shows a tree of a document.
    fn is_code_tree(&self, root: NodeRef<'a, Node>) -> bool {
        let mut keyed = 0;
        let mut left = vec![root];
        while let Some(at) = left.pop() {
            for child in at.children() {
                let Some(element) = child.value().as_element() else {
                    continue;
                };
                if !self.reading.shown(child) {
                    continue;
                }
                if html_tag(element) == "li" && is_tree_item(child) {
                    keyed += 1;
                    if keyed >= TREE_KEY_ITEMS {
                        return true;
                    }
                }
                left.push(child);
            }
        }
        false
    }

    /// A page's raw code, held in a `<pre>` it does not show, as a code block: its text as written.
    pub(super) fn raw_code_block(&mut self, pre: NodeRef<'a, Node>) {
        let mut code = written_text(pre);
        code.truncate(code.trim_end().len());
        let code = code.trim_start_matches('\n').to_string();
        let block = self.tree.append(
            self.current,
            Kind::Code {
                code,
                language: language_of_pre(pre),
            },
        );
        self.tree.update_holds(block);
    }
}

/// Whether a text is a JSON object or array as a whole document.
fn is_json_document(text: &str) -> bool {
    let text = text.trim();
    (text.starts_with('{') || text.starts_with('['))
        && serde_json::from_str::<serde_json::Value>(text).is_ok()
}

/// Whether a list item reads as a row of a document's tree.
fn is_tree_item(item: NodeRef<'_, Node>) -> bool {
    let words: String = collapsed(&written_text_up_to(item, Some(TREE_ITEM_CHARACTERS)))
        .chars()
        .take(TREE_ITEM_CHARACTERS)
        .collect();
    matches!(
        words.as_str(),
        "{" | "}" | "[" | "]" | "{\u{2026}" | "[\u{2026}"
    ) || TREE_KEY.is_match(&words)
}

/// The words a shown element holds, past what is not shown.
fn shown_text(reading: &Reading<'_>, element: NodeRef<'_, Node>) -> String {
    let mut words = String::new();
    let mut left = vec![element];
    while let Some(node) = left.pop() {
        match node.value() {
            Node::Text(text) if reading.text_shown(node) => {
                words.push_str(without_icons(&text.text).as_deref().unwrap_or(&text.text));
            }
            Node::Element(_) if node == element || reading.shown(node) => {
                words.push(' ');
                left.extend(node.children().rev());
            }
            _ => {}
        }
    }
    words
}

#[cfg(test)]
#[path = "../../../tests/unit/clean/code/mod.rs"]
mod tests;
