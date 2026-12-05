//! Where an unlaid-out page separates two elements that touch in its HTML.

use ego_tree::{NodeId, NodeRef};
use scraper::Node;

use super::Reading;
use super::elements::html_tag;
use crate::text::{
    CURRENCY, DIGIT, LETTER, UNSPACED, UPPER, WORD_ENDING, is_blank, is_spaced_letter,
};

/// What stands as a unit of its own on a line: a link, a button, a key, a date, a picture, a
/// control.
fn is_piece(tag: &str) -> bool {
    matches!(
        tag,
        "input" | "select" | "textarea" | "a" | "button" | "img" | "kbd" | "time"
    )
}

/// The pieces that show a box rather than text: they meet their neighbours as a word does.
fn is_box(tag: &str) -> bool {
    matches!(tag, "input" | "select" | "textarea" | "img")
}

/// The inline elements that only wrap words: a piece at their edge is at the edge of the line.
fn is_wrapper(tag: &str) -> bool {
    matches!(
        tag,
        "b" | "strong" | "i" | "em" | "cite" | "font" | "label" | "mark" | "small" | "span" | "u"
    )
}

/// The elements of running text.
fn is_text_inline(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "abbr"
            | "b"
            | "bdi"
            | "bdo"
            | "cite"
            | "code"
            | "data"
            | "del"
            | "dfn"
            | "em"
            | "font"
            | "i"
            | "ins"
            | "kbd"
            | "label"
            | "mark"
            | "q"
            | "s"
            | "samp"
            | "small"
            | "span"
            | "strong"
            | "sub"
            | "sup"
            | "time"
            | "u"
            | "var"
            | "wbr"
    )
}

/// Whether a space parts two characters that meet where a thing of its own touches its neighbour.
fn meet_apart(left: Option<char>, right: Option<char>) -> bool {
    let Some(right) = right.filter(|&c| is_spaced_letter(c)) else {
        return false;
    };
    left.is_some_and(|left| {
        is_spaced_letter(left)
            || (matches!(left, '.' | ',' | ';' | ':' | '!' | '?') && LETTER.has(right))
    })
}

/// What shows without text: a rule, a picture, a control.
fn is_drawn_without_text(tag: &str) -> bool {
    is_box(tag) || tag == "hr"
}

/// How many characters of an element's words are read.
const WORDS_READ: usize = 200;

/// The end of a node a character is read at.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Start,
    End,
}

fn tag_of(node: NodeRef<'_, Node>) -> &str {
    match node.value() {
        Node::Element(element) => html_tag(element),
        _ => "",
    }
}

impl<'a> Reading<'a> {
    /// Where a space goes around a shown element, before it and after it.
    pub(crate) fn apart_of(&mut self, element: NodeRef<'a, Node>) -> (bool, bool) {
        let Some(facts) = self.facts(element) else {
            return (false, false);
        };
        let tag = tag_of(element);
        if !facts.inline || tag == "li" || facts.boxed {
            return (true, true);
        }
        let after = self.needs_space_after(element);
        if facts.flow_set || is_text_inline(tag) {
            return (false, after);
        }
        let (before, around_after) = self.spaces_around_thing(element);
        (before, around_after || after)
    }

    /// Where a space goes around a thing of its own in a line.
    fn spaces_around_thing(&self, element: NodeRef<'a, Node>) -> (bool, bool) {
        let own = |end| self.edge_of(element, end).or(Some('x'));
        (
            meet_apart(self.character_beside(element, End::Start), own(End::Start)),
            meet_apart(own(End::End), self.character_beside(element, End::End)),
        )
    }

    /// The character shown right beside an element on its line, before it ([`End::Start`]) or after
    /// it ([`End::End`]).
    fn character_beside(&self, element: NodeRef<'a, Node>, side: End) -> Option<char> {
        let mut edge = element;
        loop {
            let mut beside = match side {
                End::Start => edge.prev_sibling(),
                End::End => edge.next_sibling(),
            };
            while let Some(node) = beside {
                let facing = match side {
                    End::Start => End::End,
                    End::End => End::Start,
                };
                if let Some(character) = self.edge_of(node, facing) {
                    return Some(character);
                }
                beside = match side {
                    End::Start => node.prev_sibling(),
                    End::End => node.next_sibling(),
                };
            }
            match edge.parent() {
                Some(parent) if is_wrapper(tag_of(parent)) => edge = parent,
                _ => return None,
            }
        }
    }

    /// Whether a space goes after a shown element because on the page it stands apart from the
    /// element that follows it on its line.
    pub(crate) fn needs_space_after(&mut self, element: NodeRef<'a, Node>) -> bool {
        let Some(next) = self.next_on_line(element) else {
            return false;
        };
        if !self.shows_something(next) {
            return false;
        }
        let pieces = usize::from(is_piece(tag_of(element))) + usize::from(is_piece(tag_of(next)));
        if pieces == 2 {
            return true;
        }
        if matches!(tag_of(element), "sup" | "sub") || matches!(tag_of(next), "sup" | "sub") {
            return false;
        }
        let (Some(end), Some(start)) = (
            self.edge_of(element, End::End),
            self.edge_of(next, End::Start),
        ) else {
            return false;
        };
        if self.starts_anew(element, next, end, start) {
            return true;
        }
        pieces == 1 && is_spaced_letter(end) && is_spaced_letter(start)
    }

    /// Whether two elements that touch on a line show words that start anew where they meet.
    fn starts_anew(
        &self,
        element: NodeRef<'a, Node>,
        next: NodeRef<'a, Node>,
        end: char,
        start: char,
    ) -> bool {
        let starts_phrase = WORD_ENDING.has(end) && UPPER.has(start);
        let starts_price = CURRENCY.has(start) && LETTER.has(end) && !UNSPACED.has(end);
        if !starts_phrase && !starts_price {
            return false;
        }
        let in_code = |node| self.facts(node).is_some_and(|facts| facts.in_code);
        if in_code(element) || in_code(next) {
            return false;
        }
        let next_words = self.shown_words_of(next);
        if starts_price && !starts_with_price(&next_words) {
            return false;
        }
        holds_several_words(&next_words) || holds_several_words(&self.shown_words_of(element))
    }

    /// The element right after one on its line, with nothing shown between them.
    fn next_on_line(&mut self, element: NodeRef<'a, Node>) -> Option<NodeRef<'a, Node>> {
        let mut next = self.after_end_of(element)?;
        if !next.value().is_element() {
            return None;
        }
        while is_wrapper(tag_of(next)) {
            match self.first_shown(next.first_child()) {
                Some(first) if first.value().is_element() => next = first,
                _ => break,
            }
        }
        Some(next)
    }

    /// The node shown right after an element's end, past the ends of the wrappers it ends.
    fn after_end_of(&mut self, element: NodeRef<'a, Node>) -> Option<NodeRef<'a, Node>> {
        let mut passed: Vec<NodeId> = Vec::new();
        let mut edge = element;
        let found = loop {
            if let Some(&known) = self.after_end.get(&edge.id()) {
                break known;
            }
            passed.push(edge.id());
            if let Some(next) = self.first_shown(edge.next_sibling()) {
                break Some(next.id());
            }
            match edge.parent() {
                Some(parent) if is_wrapper(tag_of(parent)) => edge = parent,
                _ => break None,
            }
        };
        for id in passed {
            self.after_end.insert(id, found);
        }
        found.and_then(|id| self.html.tree.get(id))
    }

    /// The first node from `from` on among its siblings that is text or a shown element.
    fn first_shown(&self, from: Option<NodeRef<'a, Node>>) -> Option<NodeRef<'a, Node>> {
        let mut node = from;
        while let Some(at) = node {
            match at.value() {
                Node::Text(_) if self.text_shown(at) => return Some(at),
                Node::Element(_) if self.shown(at) => return Some(at),
                _ => node = at.next_sibling(),
            }
        }
        None
    }

    /// Whether an element shows text or something drawn (a picture, a control, a rule).
    fn shows_something(&self, element: NodeRef<'a, Node>) -> bool {
        if !self.shown(element) {
            return false;
        }
        let mut left = vec![element];
        while let Some(node) = left.pop() {
            if is_drawn_without_text(tag_of(node)) {
                return true;
            }
            for child in node.children() {
                match child.value() {
                    Node::Text(text)
                        if text.text.chars().any(|c| !is_blank(c)) && self.text_shown(child) =>
                    {
                        return true;
                    }
                    Node::Element(_) if self.shown(child) => left.push(child),
                    _ => {}
                }
            }
        }
        false
    }

    /// The character a shown node shows at one end.
    fn edge_of(&self, node: NodeRef<'a, Node>, end: End) -> Option<char> {
        let mut left = vec![node];
        while let Some(at) = left.pop() {
            match at.value() {
                Node::Text(text) if self.text_shown(at) => {
                    let found = match end {
                        End::Start => text.text.chars().next(),
                        End::End => text.text.chars().next_back(),
                    };
                    if found.is_some() {
                        return found;
                    }
                }
                Node::Element(_) if self.shown(at) => {
                    if is_box(tag_of(at)) {
                        return Some('x');
                    }
                    match end {
                        End::Start => left.extend(at.children().rev()),
                        End::End => left.extend(at.children()),
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The first `WORDS_READ` characters or so an element shows, white space as written.
    fn shown_words_of(&self, element: NodeRef<'a, Node>) -> String {
        let mut words = String::new();
        let mut read = 0;
        let mut left = vec![element];
        while let Some(node) = left.pop() {
            if read > WORDS_READ {
                break;
            }
            match node.value() {
                Node::Text(text) if self.text_shown(node) => {
                    words.push_str(&text.text);
                    read += text.text.chars().count();
                }
                Node::Element(_) if node == element || self.shown(node) => {
                    left.extend(node.children().rev());
                }
                _ => {}
            }
        }
        words
    }
}

/// Words that start with an amount of money: a currency sign, then a digit.
fn starts_with_price(words: &str) -> bool {
    let mut chars = words.chars();
    chars.next().is_some_and(|c| CURRENCY.has(c)) && chars.next().is_some_and(|c| DIGIT.has(c))
}

/// Words that hold more than one word: white space between two shown characters.
fn holds_several_words(words: &str) -> bool {
    let mut seen_word = false;
    let mut space_after_word = false;
    for c in words.chars() {
        if is_blank(c) {
            space_after_word |= seen_word;
        } else if space_after_word {
            return true;
        } else {
            seen_word = true;
        }
    }
    false
}

#[cfg(test)]
#[path = "../../tests/unit/read/touching.rs"]
mod tests;
