//! A page's repeated items (read/items.rs) written so each card is one list item with everything it
//! shows, in page order.

use std::collections::HashMap;

use super::lists;
use super::tree::{Id, Kind, Tree};
use crate::read::IdMap;
use crate::read::items::CardList;

/// What kind of card an item is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Card {
    /// Its one linked heading is its title.
    Titled,
    /// It has no heading.
    Untitled,
}

/// A parent's children with its cards written as list items (see the module's comment).
pub(super) fn listed(tree: &mut Tree<'_>, parent: Id, list: &CardList, made: &IdMap<Id>) {
    let mut item_of: HashMap<Id, usize> = HashMap::new();
    for (element, &item) in &list.items {
        if let Some(&node) = made.get(element)
            && node < tree.len()
            && tree.get(node).parent == parent
        {
            item_of.insert(node, item);
        }
    }
    if item_of.is_empty() {
        return;
    }
    let placed: Vec<(Id, Option<usize>)> = tree
        .children(parent)
        .into_iter()
        .map(|node| (node, item_of.get(&node).copied()))
        .collect();
    let Some(mut cards) = cards_of(tree, &placed) else {
        return;
    };
    let mut shown = 0;
    let mut titled = Vec::new();
    let mut all_cards = true;
    let mut kinds = Vec::new();
    for (&item, nodes) in &cards {
        if !nodes.iter().any(|&node| tree.shows_words(node)) {
            continue;
        }
        shown += 1;
        let kind = card_kind(tree, nodes);
        all_cards &= kind.is_some();
        if kind == Some(Card::Titled) {
            titled.push(item);
        }
        kinds.push(item);
    }
    let titled_list = titled.len() >= list.least && titled.len() * 2 >= shown;
    let cards_list = shown >= list.least && all_cards;
    if !titled_list && !cards_list {
        return;
    }
    let written = if titled_list { titled } else { kinds };
    let mut out = Vec::new();
    let mut items = Vec::new();
    let mut between = Vec::new();
    let close = |tree: &mut Tree<'_>, items: &mut Vec<Id>, out: &mut Vec<Id>| {
        if items.is_empty() {
            return;
        }
        let list = tree.make(Kind::List {
            ordered: false,
            start: 1,
        });
        tree.set_children(list, items);
        tree.update_holds(list);
        lists::written(tree, list);
        out.push(list);
        items.clear();
    };
    for (node, item) in placed {
        match item.filter(|item| written.contains(item)) {
            None if tree.shows_words(node) => {
                close(tree, &mut items, &mut out);
                out.append(&mut between);
                out.push(node);
            }
            None if items.is_empty() => out.push(node),
            None => between.push(node),
            Some(item) => {
                let Some(nodes) = cards.remove(&item) else {
                    continue;
                };
                // What shows nothing between two cards is none of the list's.
                between.clear();
                let content = as_lines(tree, &nodes);
                let card = tree.make(Kind::Item);
                tree.set_children(card, &content);
                tree.update_holds(card);
                items.push(card);
            }
        }
    }
    close(tree, &mut items, &mut out);
    out.append(&mut between);
    tree.set_children(parent, &out);
    tree.update_holds(parent);
}

/// Each card's nodes, by its place, when the nodes keep every card's together.
fn cards_of(tree: &Tree<'_>, placed: &[(Id, Option<usize>)]) -> Option<HashMap<usize, Vec<Id>>> {
    let mut cards: HashMap<usize, Vec<Id>> = HashMap::new();
    let mut open = None;
    for &(node, item) in placed {
        let Some(item) = item else {
            if tree.shows_words(node) {
                open = None;
            }
            continue;
        };
        match cards.get_mut(&item) {
            Some(_) if open != Some(item) => return None,
            Some(nodes) => nodes.push(node),
            None => {
                cards.insert(item, vec![node]);
            }
        }
        open = Some(item);
    }
    Some(cards)
}

/// The kind of card an item's nodes are, none when they are no card.
fn card_kind(tree: &Tree<'_>, nodes: &[Id]) -> Option<Card> {
    if lines_shown_by(tree, nodes) < 2 || lists::lists_alone_in(tree, nodes).is_some() {
        return None;
    }
    let mut headings = Vec::new();
    let mut left: Vec<Id> = nodes.to_vec();
    while let Some(node) = left.pop() {
        match tree.kind(node) {
            Kind::Table(_) | Kind::Code { .. } => return None,
            Kind::Heading(level) => headings.push((node, *level)),
            _ => {}
        }
        left.extend(tree.children(node));
    }
    let Some(&(_, level)) = headings.first() else {
        return Some(Card::Untitled);
    };
    let linked = headings
        .iter()
        .filter(|&&(heading, _)| leads_somewhere(tree, heading))
        .count();
    (headings.iter().all(|&(_, other)| other == level) && linked == 1).then_some(Card::Titled)
}

/// Whether a node is or holds a link.
fn leads_somewhere(tree: &Tree<'_>, node: Id) -> bool {
    let mut left = vec![node];
    while let Some(at) = left.pop() {
        if matches!(tree.kind(at), Kind::Link(_) | Kind::LinkLine(_)) {
            return true;
        }
        left.extend(tree.children(at));
    }
    false
}

/// Whether a node is a block that shows words, or holds one.
fn shows_block(tree: &Tree<'_>, node: Id) -> bool {
    tree.shows_words(node)
        && (tree.kind(node).is_block()
            || (tree.get(node).holds.block
                && tree
                    .children(node)
                    .into_iter()
                    .any(|child| shows_block(tree, child))))
}

/// Whether a node is a paragraph: a block of words that holds no block showing words.
fn is_paragraph(tree: &Tree<'_>, node: Id) -> bool {
    matches!(tree.kind(node), Kind::Block)
        && tree.shows_words(node)
        && !tree
            .children(node)
            .into_iter()
            .any(|child| shows_block(tree, child))
}

/// The lines the nodes show words or an image on.
fn lines_shown_by(tree: &Tree<'_>, nodes: &[Id]) -> usize {
    let mut lines = 0;
    let mut in_run = false;
    for &node in nodes {
        let breaks = matches!(tree.kind(node), Kind::Break);
        if !breaks && !shows_block(tree, node) {
            in_run |= tree.shows_words(node);
            continue;
        }
        if in_run {
            lines += 1;
        }
        in_run = false;
        if !breaks {
            // A link around blocks and a block written as one line are each one line, whatever they
            // hold.
            let children = tree.children(node);
            lines += if children.is_empty()
                || matches!(tree.kind(node), Kind::LinkLine(_) | Kind::Line)
            {
                1
            } else {
                lines_shown_by(tree, &children)
            };
        }
    }
    lines + usize::from(in_run)
}

/// A line of a card.
enum Line {
    /// A paragraph: a block of words alone.
    Paragraph(Id),
    /// A block written as one line: a link around blocks, a row's line.
    Single(Id),
    /// A heading, written in bold.
    Heading(Id),
    /// A run of inline nodes beside a block.
    Run(Vec<Id>),
}

/// A card's nodes with the paragraphs that follow one another made one paragraph, a line break
/// between each two (see the module's comment), at every depth but within a list.
fn as_lines(tree: &mut Tree<'_>, nodes: &[Id]) -> Vec<Id> {
    for &node in nodes {
        let inner = match tree.kind(node) {
            Kind::Block => true,
            Kind::Span => tree.get(node).holds.block,
            _ => false,
        };
        if inner {
            let children = tree.children(node);
            let written = as_lines(tree, &children);
            if written != children {
                tree.set_children(node, &written);
                tree.update_holds(node);
            }
        }
    }
    let flat: Vec<Id> = nodes
        .iter()
        .flat_map(|&node| lines_in(tree, node))
        .collect();
    if !flat.iter().any(|&node| shows_block(tree, node)) {
        return nodes.to_vec();
    }
    let mut out = Vec::new();
    let mut lines = Vec::new();
    let mut run = Vec::new();
    for node in flat {
        if !shows_block(tree, node) {
            if !tree.kind(node).is_block() {
                run.push(node);
            }
            continue;
        }
        if run.iter().any(|&inline| tree.shows_words(inline)) {
            lines.push(Line::Run(std::mem::take(&mut run)));
        }
        run.clear();
        if is_paragraph(tree, node) {
            lines.push(Line::Paragraph(node));
        } else if matches!(tree.kind(node), Kind::LinkLine(_) | Kind::Line) {
            lines.push(Line::Single(node));
        } else if matches!(tree.kind(node), Kind::Heading(_)) {
            lines.push(Line::Heading(node));
        } else {
            joined(tree, &mut lines, &mut out);
            out.push(node);
        }
    }
    if run.iter().any(|&inline| tree.shows_words(inline)) {
        lines.push(Line::Run(run));
    }
    joined(tree, &mut lines, &mut out);
    out
}

/// A block that holds paragraphs and nothing else with words, as those paragraphs.
fn lines_in(tree: &Tree<'_>, node: Id) -> Vec<Id> {
    if matches!(tree.kind(node), Kind::Span) && tree.get(node).holds.block {
        return tree
            .children(node)
            .into_iter()
            .flat_map(|child| lines_in(tree, child))
            .collect();
    }
    if !matches!(tree.kind(node), Kind::Block) || is_paragraph(tree, node) {
        return vec![node];
    }
    let children = tree.children(node);
    let paragraphs = children
        .iter()
        .all(|&child| is_paragraph(tree, child) || !tree.shows_words(child));
    if paragraphs {
        children
            .into_iter()
            .filter(|&child| is_paragraph(tree, child))
            .collect()
    } else {
        vec![node]
    }
}

/// The lines gathered so far put in `out`.
fn joined(tree: &mut Tree<'_>, lines: &mut Vec<Line>, out: &mut Vec<Id>) {
    if let [line] = lines.as_slice() {
        match line {
            Line::Paragraph(node) | Line::Single(node) => out.push(*node),
            Line::Heading(node) => {
                let bold = in_bold(tree, *node);
                let paragraph = tree.make(Kind::Block);
                tree.set_children(paragraph, &[bold]);
                tree.update_holds(paragraph);
                out.push(paragraph);
            }
            Line::Run(run) => out.extend(run),
        }
        lines.clear();
        return;
    }
    if lines.is_empty() {
        return;
    }
    let paragraph = tree.make(Kind::Block);
    let mut content = Vec::new();
    for (at, line) in lines.drain(..).enumerate() {
        if at > 0 {
            content.push(tree.make(Kind::Break));
        }
        match line {
            // What shows nothing in it but a block, which would end the line, is left out.
            Line::Paragraph(node) => content.extend(
                tree.children(node)
                    .into_iter()
                    .filter(|&child| tree.shows_words(child) || !tree.kind(child).is_block()),
            ),
            Line::Single(node) => content.push(in_line(tree, node)),
            Line::Heading(node) => content.push(in_bold(tree, node)),
            Line::Run(run) => content.extend(run),
        }
    }
    tree.set_children(paragraph, &content);
    tree.update_holds(paragraph);
    out.push(paragraph);
}

/// A heading's words in bold.
fn in_bold(tree: &mut Tree<'_>, heading: Id) -> Id {
    let bold = tree.make(Kind::Strong);
    let words = tree.children(heading);
    tree.set_children(bold, &words);
    tree.update_holds(bold);
    bold
}

/// A block written as one line as it stands in a run of words.
fn in_line(tree: &mut Tree<'_>, node: Id) -> Id {
    let Kind::LinkLine(href) = tree.kind(node) else {
        return node;
    };
    let link = tree.make(Kind::Link(href.clone()));
    let line = tree.make(Kind::Line);
    let words = tree.children(node);
    tree.set_children(line, &words);
    tree.update_holds(line);
    tree.set_children(link, &[line]);
    tree.update_holds(link);
    link
}

#[cfg(test)]
#[path = "../../tests/unit/clean/cards.rs"]
mod tests;
