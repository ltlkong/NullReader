//! The words an element shows on one line: what tells a card's title.

use ego_tree::NodeRef;
use scraper::Node;

use super::elements::html_tag;
use super::{Reading, State};
use crate::text::is_blank;

/// A node of an element's words entered, or a shown element left.
enum Step<'a> {
    Enter(NodeRef<'a, Node>),
    Leave(NodeRef<'a, Node>),
}

impl<'a> Reading<'a> {
    /// The words an element shows on one line, each run of white space one space, its ends trimmed.
    pub(crate) fn line_words(&mut self, element: NodeRef<'a, Node>, most: usize) -> Option<String> {
        if let Some(known) = self
            .lines
            .get(&most)
            .and_then(|kept| kept.get(&element.id()))
        {
            return known.clone();
        }
        let words = self.read_line_words(element, most);
        self.lines
            .entry(most)
            .or_default()
            .insert(element.id(), words.clone());
        words
    }

    fn read_line_words(&mut self, element: NodeRef<'a, Node>, most: usize) -> Option<String> {
        let mut line = Line::default();
        let mut left = vec![Step::Enter(element)];
        while let Some(step) = left.pop() {
            match step {
                Step::Enter(node) => match node.value() {
                    Node::Text(text) if self.text_shown(node) => line.push(&text.text),
                    Node::Element(inner) => {
                        if node != element {
                            let Some(facts) = self.facts(node) else {
                                continue;
                            };
                            if facts.state == State::Hidden {
                                if let Some(name) = self.icon_name(node) {
                                    line.push(" ");
                                    line.push(&name);
                                    line.push(" ");
                                }
                                continue;
                            }
                            if html_tag(inner) == "br" {
                                return None;
                            }
                            if self.apart_of(node).0 {
                                line.push(" ");
                            }
                            left.push(Step::Leave(node));
                        }
                        left.extend(node.children().rev().map(Step::Enter));
                    }
                    _ => {}
                },
                Step::Leave(node) => {
                    if self.apart_of(node).1 {
                        line.push(" ");
                    }
                }
            }
            if line.characters > most {
                return None;
            }
        }
        Some(line.words)
    }
}

/// Words gathered on a line: white space one space, none at either end, and how many characters
/// they hold.
#[derive(Default)]
struct Line {
    words: String,
    characters: usize,
    space: bool,
}

impl Line {
    fn push(&mut self, text: &str) {
        for c in text.chars() {
            if is_blank(c) {
                self.space = !self.words.is_empty();
            } else {
                if self.space {
                    self.words.push(' ');
                    self.characters += 1;
                    self.space = false;
                }
                self.words.push(c);
                self.characters += 1;
            }
        }
    }
}
