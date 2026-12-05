//! Prices drawn across pieces (`$`, `105`, a raised `99`) are written as read aloud: `$105.92`.

use std::sync::LazyLock;

use ego_tree::NodeRef;
use regex::Regex;
use scraper::Node;

use super::elements::html_tag;
use super::{IdSet, Reading, State};
use crate::text::{collapsed, is_blank};

/// How much smaller than its amount cents are drawn, at most: a font under 80% of the amount's.
const CENTS_FONT_SHARE: f32 = 0.8;

/// The most characters a piece of a price holds.
const PRICE_PIECE_CHARACTERS: usize = 24;

/// A price's whole amount: digits in groups of three (`1,299`, `1.299`, `1 299`), or digits alone.
const AMOUNT: &str = r"(?:[0-9]{1,3}(?:[,.\u{a0}\u{202f}][0-9]{3})+|[0-9]+)";

/// A currency sign anywhere: what a price starts with.
static SIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Sc}").expect("compiles"));

/// Words that end in a currency sign: what a price's amount follows.
static SIGN_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Sc}$").expect("compiles"));

/// Words that end in a price's whole amount after its currency sign.
static AMOUNT_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"\p{{Sc}}\s*{AMOUNT}$")).expect("compiles"));

/// Words that end in a price's whole amount and its point.
static POINTED_AMOUNT_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"\p{{Sc}}\s*{AMOUNT}[.,]$")).expect("compiles"));

/// A piece that is all of a price's amount.
static AMOUNT_PIECE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"^{AMOUNT}(?:[.,][0-9]{{0,2}})?$")).expect("compiles"));

/// Cents as their own piece: two digits.
static CENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{2}$").expect("compiles"));

/// Cents after their point (`.99`).
static POINTED_CENTS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[.,][0-9]{2}$").expect("compiles"));

/// An amount whose groups are parted by points (`1.299`): its cents take a comma.
static POINT_GROUPED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\.[0-9]{3}$").expect("compiles"));

/// Words that are only a price's characters: currency signs, digits, points and white space.
static PRICE_CHARACTERS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\p{Sc}0-9.,\s]+$").expect("compiles"));

/// What a node of a price is written as.
#[derive(Clone, Debug)]
pub(crate) enum PricePart {
    /// Its first piece, written as it stands but for the space after it.
    First,
    /// Its first piece, an element written as its words alone (all a price's characters), a space
    /// before it where the page sets it apart.
    FirstWords { words: String, space_before: bool },
    /// A later piece: its words after what joins them on, a space after them where the price ends
    /// set apart from what follows.
    Joined { words: String, space_after: bool },
    /// White space between pieces: not written.
    Between,
}

/// One piece of an element's words, as prices are read across them.
struct Piece<'a> {
    node: NodeRef<'a, Node>,
    /// Its words as shown; none for a piece that cannot be part of a price, and for white space.
    words: Option<String>,
    /// Its tag; none for a text.
    tag: Option<&'a str>,
    /// Its font's size, CSS px.
    font_px: Option<f32>,
    /// Raised above its line by its style.
    raised: bool,
    /// A decimal point written right after it and not shown.
    point_after: Option<char>,
}

impl<'a> Reading<'a> {
    /// What a node is written as in a price that runs across its parent's children.
    pub(crate) fn price_part(&mut self, node: NodeRef<'a, Node>) -> Option<PricePart> {
        let parent = node.parent()?;
        if self.price_parents.is_none() {
            self.price_parents = Some(price_parents(self));
        }
        if !self
            .price_parents
            .as_ref()
            .is_some_and(|parents| parents.contains(&parent.id()))
        {
            return None;
        }
        if self.priced.insert(parent.id()) {
            self.read_prices(parent);
        }
        self.prices.get(&node.id()).cloned()
    }

    /// The prices across an element's children, each of their nodes' parts put in `prices`.
    fn read_prices(&mut self, parent: NodeRef<'a, Node>) {
        // Every child but white space and what is not shown, in order, as a piece; white space as
        // no piece.
        let mut parts: Vec<(NodeRef<'a, Node>, Option<Piece<'a>>)> = Vec::new();
        let parent_font = self.cascade.font_px(parent);
        let parent_raised = self.cascade.raised(parent.id());
        let mut last: Option<usize> = None;
        for child in parent.children() {
            match child.value() {
                Node::Text(text) => {
                    if !self.text_shown(child) {
                        continue;
                    }
                    let piece = (!text.text.chars().all(is_blank)).then(|| Piece {
                        node: child,
                        words: Some(text.text.to_string()),
                        tag: None,
                        font_px: parent_font,
                        raised: parent_raised,
                        point_after: None,
                    });
                    parts.push((child, piece));
                }
                Node::Element(element) => {
                    let Some(facts) = self.facts(child) else {
                        continue;
                    };
                    let tag = html_tag(element);
                    let piece = match facts.state {
                        State::Hidden => {
                            if self.icon_name(child).is_some() {
                                Some(no_price(child))
                            } else {
                                // A point written and not shown after a piece with words is that
                                // piece's.
                                let point = lone_point(child);
                                if let Some(at) = last
                                    && let Some(piece) = parts[at].1.as_mut()
                                    && piece.words.is_some()
                                    && piece.point_after.is_none()
                                {
                                    piece.point_after = point;
                                }
                                continue;
                            }
                        }
                        State::Out => Some(no_price(child)),
                        State::Shown if tag == "br" => Some(no_price(child)),
                        State::Shown => Some(Piece {
                            node: child,
                            words: self.piece_words(child),
                            tag: Some(tag),
                            font_px: self.cascade.font_px(child),
                            raised: self.cascade.raised(child.id()),
                            point_after: self.point_after(child),
                        }),
                    };
                    parts.push((child, piece));
                }
                _ => continue,
            }
            if parts.last().is_some_and(|(_, piece)| piece.is_some()) {
                last = Some(parts.len() - 1);
            }
        }
        // What joins each piece to the price before it.
        let mut joins: Vec<Option<String>> = vec![None; parts.len()];
        let mut read = String::new();
        let mut before: Option<usize> = None;
        for at in 0..parts.len() {
            let Some(piece) = &parts[at].1 else {
                continue;
            };
            let join = before.and_then(|before| {
                price_join(&read, parts[before].1.as_ref().expect("a piece"), piece)
            });
            let words = piece.words.as_deref().map_or("", str::trim);
            match &join {
                Some(join) => {
                    read.push_str(join);
                    read.push_str(words);
                }
                None => read = words.to_string(),
            }
            joins[at] = join;
            before = Some(at);
        }
        // Each price from its first piece to its last.
        let mut first = 0;
        while first < parts.len() {
            let Some(piece) = &parts[first].1 else {
                first += 1;
                continue;
            };
            let mut end = first;
            for at in first + 1..parts.len() {
                if parts[at].1.is_none() {
                    continue;
                }
                if joins[at].is_none() {
                    break;
                }
                end = at;
            }
            if end == first {
                first += 1;
                continue;
            }
            let opening = match (&piece.tag, &piece.words) {
                (Some(_), Some(words)) if PRICE_CHARACTERS.is_match(words) => {
                    PricePart::FirstWords {
                        words: words.trim().to_string(),
                        space_before: self.apart_of(piece.node).0,
                    }
                }
                _ => PricePart::First,
            };
            self.prices.insert(parts[first].0.id(), opening);
            let space_after = match parts[end].0.value() {
                Node::Text(text) => text.text.ends_with(is_blank),
                _ => self.apart_of(parts[end].0).1,
            };
            for at in first + 1..=end {
                let part = match &parts[at].1 {
                    None => PricePart::Between,
                    Some(piece) => PricePart::Joined {
                        words: format!(
                            "{}{}",
                            joins[at].as_deref().unwrap_or(""),
                            piece.words.as_deref().map_or("", str::trim)
                        ),
                        space_after: at == end && space_after,
                    },
                };
                self.prices.insert(parts[at].0.id(), part);
            }
            first = end + 1;
        }
    }

    /// The words an element shows as a piece of a price.
    fn piece_words(&mut self, element: NodeRef<'a, Node>) -> Option<String> {
        let mut words = String::new();
        let mut characters = 0;
        let mut left: Vec<NodeRef<'a, Node>> = element.children().rev().collect();
        while let Some(node) = left.pop() {
            match node.value() {
                Node::Text(text) if self.text_shown(node) => {
                    characters += text.text.chars().filter(|&c| !is_blank(c)).count();
                    words.push_str(&text.text);
                }
                Node::Element(inner) => match self.facts(node).map(|facts| facts.state) {
                    Some(State::Shown | State::Out) if html_tag(inner) == "br" => return None,
                    Some(State::Shown | State::Out) => left.extend(node.children().rev()),
                    Some(State::Hidden) => {
                        if let Some(name) = self.icon_name(node) {
                            characters += name.chars().filter(|&c| !is_blank(c)).count();
                            words.push(' ');
                            words.push_str(&name);
                            words.push(' ');
                        }
                    }
                    None => {}
                },
                _ => {}
            }
            if characters > PRICE_PIECE_CHARACTERS {
                return None;
            }
        }
        let spaced = spaced(&words);
        (spaced.trim().chars().count() <= PRICE_PIECE_CHARACTERS).then_some(spaced)
    }

    /// The decimal point written and not shown right after an element's last words, inside it.
    fn point_after(&self, element: NodeRef<'a, Node>) -> Option<char> {
        let mut point = None;
        let mut words = false;
        let mut left: Vec<NodeRef<'a, Node>> = element.children().rev().collect();
        while let Some(node) = left.pop() {
            match node.value() {
                Node::Text(text) if self.text_shown(node) && !text.text.chars().all(is_blank) => {
                    words = true;
                    point = None;
                }
                Node::Element(inner) => match self.facts(node).map(|facts| facts.state) {
                    Some(State::Hidden) => {
                        if words && point.is_none() {
                            point = lone_point(node);
                        }
                    }
                    Some(_) if html_tag(inner) == "br" => {
                        words = false;
                        point = None;
                    }
                    Some(_) => left.extend(node.children().rev()),
                    None => {}
                },
                _ => {}
            }
        }
        point
    }
}

/// The parents whose children a price may run across.
fn price_parents(reading: &mut Reading<'_>) -> IdSet {
    let mut parents = IdSet::default();
    let texts: Vec<_> = reading
        .html
        .tree
        .root()
        .descendants()
        .filter(|node| {
            node.value()
                .as_text()
                .is_some_and(|text| SIGN.is_match(&text.text))
        })
        .collect();
    for text in texts {
        let mut at = text;
        while let Some(parent) = at.parent() {
            if !parents.insert(parent.id()) || !parent.value().is_element() {
                break;
            }
            if reading.facts(parent).is_none() || reading.piece_words(parent).is_none() {
                break;
            }
            at = parent;
        }
    }
    parents
}

/// A piece that is no part of a price.
fn no_price(node: NodeRef<'_, Node>) -> Piece<'_> {
    Piece {
        node,
        words: None,
        tag: None,
        font_px: None,
        raised: false,
        point_after: None,
    }
}

/// The decimal point an element's text is, white space aside.
fn lone_point(element: NodeRef<'_, Node>) -> Option<char> {
    let text: String = element
        .descendants()
        .filter_map(|node| node.value().as_text().map(|text| &*text.text))
        .collect();
    let mut characters = text.chars().filter(|&c| !is_blank(c));
    match (characters.next(), characters.next()) {
        (Some(point @ ('.' | ',')), None) => Some(point),
        _ => None,
    }
}

/// Whether the page tells `cents` apart as cents with no point shown.
fn told_apart(cents: &Piece<'_>, amount: &Piece<'_>) -> bool {
    if amount.point_after.is_some() || cents.tag == Some("sup") || cents.raised {
        return true;
    }
    matches!((cents.font_px, amount.font_px), (Some(cents), Some(amount)) if cents < amount * CENTS_FONT_SHARE)
}

/// What joins `piece` to the price read so far.
fn price_join(read: &str, before: &Piece<'_>, piece: &Piece<'_>) -> Option<String> {
    let words = piece.words.as_deref()?.trim();
    if SIGN_END.is_match(read) {
        return AMOUNT_PIECE.is_match(words).then(String::new);
    }
    if POINTED_AMOUNT_END.is_match(read) {
        return CENTS.is_match(words).then(String::new);
    }
    if !AMOUNT_END.is_match(read) {
        return None;
    }
    if matches!(words, "." | ",") || POINTED_CENTS.is_match(words) {
        return Some(String::new());
    }
    if !CENTS.is_match(words) || !told_apart(piece, before) {
        return None;
    }
    let point = before
        .point_after
        .unwrap_or(if POINT_GROUPED.is_match(read) {
            ','
        } else {
            '.'
        });
    Some(point.to_string())
}

/// White space made single spaces, the ends kept.
fn spaced(text: &str) -> String {
    let collapsed = collapsed(text);
    if collapsed.is_empty() {
        return if text.is_empty() {
            String::new()
        } else {
            " ".to_string()
        };
    }
    let before = if text.starts_with(is_blank) { " " } else { "" };
    let after = if text.ends_with(is_blank) { " " } else { "" };
    format!("{before}{collapsed}{after}")
}

#[cfg(test)]
#[path = "../../tests/unit/read/prices.rs"]
mod tests;
