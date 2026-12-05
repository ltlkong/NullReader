//! Headings as a reader uses them.

use super::tree::{Id, Kind, NONE, ROOT, Tree};

/// The deepest heading Markdown writes.
const DEEPEST_LEVEL: u8 = 6;

/// The most lines a heading's blocks make that are still one heading.
const HEADING_LINES: usize = 2;

/// The most characters of words a heading's blocks hold that are still one heading.
const HEADING_CHARACTERS: usize = 120;

/// A heading that holds blocks, as Markdown can write it: a heading is one line of words.
pub(super) fn heading_and_body(tree: &mut Tree<'_>, heading: Id) {
    let children = tree.children(heading);
    if is_one_heading(tree, heading) {
        inline(tree, &children);
        tree.update_holds(heading);
        return;
    }
    let (line, rest) = first_line(tree, children);
    if !line.iter().any(|&node| tree.shows_words(node)) {
        tree.get_mut(heading).kind = Kind::Block;
        tree.set_children(heading, &rest);
        tree.update_holds(heading);
        return;
    }
    inline(tree, &line);
    tree.set_children(heading, &line);
    tree.update_holds(heading);
    if rest.iter().any(|&node| tree.shows_words(node)) {
        let parent = tree.get(heading).parent;
        debug_assert_eq!(tree.get(parent).last, heading, "the heading just left");
        let body = tree.append(parent, Kind::Block);
        tree.set_children(body, &rest);
        tree.update_holds(body);
    }
}

/// Whether a node is or holds a block: it starts a line of its own.
fn holds_block(tree: &Tree<'_>, id: Id) -> bool {
    let node = tree.get(id);
    node.kind.is_block() || node.holds.block
}

/// Whether a heading's content makes one heading's worth.
fn is_one_heading(tree: &Tree<'_>, heading: Id) -> bool {
    if tree.words_within(heading, HEADING_CHARACTERS).is_none() {
        return false;
    }
    let mut lines = 0;
    let mut run = false;
    let mut left: Vec<(Id, bool)> = tree
        .children(heading)
        .into_iter()
        .rev()
        .map(|child| (child, false))
        .collect();
    while let Some((id, leaving)) = left.pop() {
        let kind = tree.kind(id);
        if leaving {
            if matches!(kind, Kind::Block | Kind::LinkLine(_)) {
                lines += usize::from(std::mem::take(&mut run));
            }
            continue;
        }
        if !holds_block(tree, id) {
            run |= tree.shows_words(id);
            continue;
        }
        lines += usize::from(std::mem::take(&mut run));
        if lines > HEADING_LINES {
            return false;
        }
        if !tree.shows_words(id) {
            continue;
        }
        match kind {
            Kind::Block | Kind::Span => {
                left.push((id, true));
                left.extend(
                    tree.children(id)
                        .into_iter()
                        .rev()
                        .map(|child| (child, false)),
                );
            }
            Kind::LinkLine(_) => {
                run = true;
                left.push((id, true));
            }
            _ => return false,
        }
    }
    lines + usize::from(run) <= HEADING_LINES
}

/// The first line of `nodes`, taken out, and what follows it, in order and whole.
fn first_line(tree: &mut Tree<'_>, nodes: Vec<Id>) -> (Vec<Id>, Vec<Id>) {
    // The wrappers the line is in, each with the nodes after it.
    let mut wrappers: Vec<(Id, Vec<Id>)> = Vec::new();
    let mut nodes = nodes;
    let (line, mut rest) = 'line: loop {
        let mut run = Vec::new();
        let mut inside = None;
        for (at, &node) in nodes.iter().enumerate() {
            if !holds_block(tree, node) {
                run.push(node);
                continue;
            }
            if run.iter().any(|&node| tree.shows_words(node)) {
                break 'line (run, nodes[at..].to_vec());
            }
            if !tree.shows_words(node) {
                continue;
            }
            match tree.kind(node) {
                Kind::Block | Kind::Span => {
                    inside = Some(at);
                    break;
                }
                Kind::LinkLine(_) => break 'line (vec![node], nodes[at + 1..].to_vec()),
                _ => break 'line (Vec::new(), nodes[at..].to_vec()),
            }
        }
        let Some(at) = inside else {
            break (run, Vec::new());
        };
        wrappers.push((nodes[at], nodes[at + 1..].to_vec()));
        nodes = tree.children(nodes[at]);
    };
    while let Some((wrapper, after)) = wrappers.pop() {
        let mut outer = Vec::new();
        if rest.iter().any(|&node| tree.shows_words(node)) {
            tree.set_children(wrapper, &rest);
            tree.update_holds(wrapper);
            outer.push(wrapper);
        }
        outer.extend(after);
        rest = outer;
    }
    (line, rest)
}

/// Nodes made to run in one line.
fn inline(tree: &mut Tree<'_>, nodes: &[Id]) {
    let mut order = Vec::new();
    let mut left: Vec<Id> = nodes.to_vec();
    while let Some(id) = left.pop() {
        if !holds_block(tree, id) {
            continue;
        }
        order.push(id);
        left.extend(tree.children(id));
    }
    for &id in order.iter().rev() {
        let mut children = tree.children(id);
        match tree.kind(id).clone() {
            Kind::Block => tree.get_mut(id).kind = Kind::Span,
            Kind::LinkLine(href) => {
                let link = tree.make(Kind::Link(href));
                tree.set_children(link, &children);
                tree.update_holds(link);
                tree.get_mut(id).kind = Kind::Span;
                children = vec![link];
            }
            _ => {
                tree.update_holds(id);
                continue;
            }
        }
        let before = tree.make(Kind::Space);
        let after = tree.make(Kind::Space);
        children.insert(0, before);
        children.push(after);
        tree.set_children(id, &children);
        tree.update_holds(id);
    }
}

/// A link around a heading put on its first heading: what the heading holds is the link's words.
pub(super) fn link_first_heading(tree: &mut Tree<'_>, link: Id) {
    let Kind::Link(href) = tree.kind(link).clone() else {
        return;
    };
    let Some(heading) = first_heading_in(tree, link) else {
        return;
    };
    let words = tree.make(Kind::Link(href));
    let children = tree.children(heading);
    tree.set_children(words, &children);
    tree.update_holds(words);
    tree.set_children(heading, &[words]);
    tree.update_holds(heading);
}

/// The first heading under a node, in order.
fn first_heading_in(tree: &Tree<'_>, id: Id) -> Option<Id> {
    let mut left = vec![id];
    while let Some(node) = left.pop() {
        if node != id && matches!(tree.kind(node), Kind::Heading(_)) {
            return Some(node);
        }
        let mut child = tree.get(node).last;
        while child != NONE {
            left.push(child);
            child = tree.get(child).prev;
        }
    }
    None
}

/// No heading inside a list item.
pub(super) fn out_of_items(tree: &mut Tree<'_>) {
    let mut left = vec![(ROOT, false)];
    while let Some((id, within)) = left.pop() {
        let is_item = matches!(tree.kind(id), Kind::Item);
        let within = within || is_item;
        let children = tree.children(id);
        let alone = is_item
            && children
                .iter()
                .filter(|&&child| tree.shows_words(child))
                .count()
                == 1;
        for child in children {
            if within && matches!(tree.kind(child), Kind::Heading(_)) {
                tree.get_mut(child).kind = if alone { Kind::Span } else { Kind::BoldLine };
            }
            left.push((child, within));
        }
    }
}

/// The headings written at the levels of their outline (`outline_levels`).
pub(super) fn outline(tree: &mut Tree<'_>) {
    let mut headings = Vec::new();
    let mut left = vec![ROOT];
    while let Some(node) = left.pop() {
        if let Kind::Heading(level) = *tree.kind(node) {
            headings.push((node, level));
        }
        let mut child = tree.get(node).last;
        while child != NONE {
            left.push(child);
            child = tree.get(child).prev;
        }
    }
    let levels = outline_levels(&headings.iter().map(|&(_, level)| level).collect::<Vec<_>>());
    for ((node, _), level) in headings.into_iter().zip(levels) {
        tree.get_mut(node).kind = Kind::Heading(level);
    }
}

/// The levels headings of `levels` (in page order) are written at, as an outline a reader can use.
pub(crate) fn outline_levels(levels: &[u8]) -> Vec<u8> {
    let title_at = levels.iter().position(|&level| level == 1);
    let mut down = 0;
    let mut open: Vec<(u8, u8)> = Vec::new();
    levels
        .iter()
        .enumerate()
        .map(|(at, &level)| {
            if level == 1 {
                down = u8::from(Some(at) != title_at);
            }
            let sectioned = level + down;
            while open.last().is_some_and(|&(above, _)| above > sectioned) {
                open.pop();
            }
            let written = match open.last() {
                None => sectioned.min(DEEPEST_LEVEL),
                Some(&(above, written)) if above == sectioned => written,
                Some(&(_, written)) => (written + 1).min(DEEPEST_LEVEL),
            };
            if open.last().is_some_and(|&(above, _)| above == sectioned) {
                open.pop();
            }
            open.push((sectioned, written));
            written
        })
        .collect()
}

#[cfg(test)]
#[path = "../../tests/unit/clean/headings.rs"]
mod tests;
