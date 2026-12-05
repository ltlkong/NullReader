//! A page's kind as the set of tag paths it is built of (`body/div/main/ul/li`), each hashed.

use std::collections::BTreeSet;

use html_markdown::{Element, ParsedPage};
use scraper::ElementRef;

use crate::dom::Dom;
use crate::dom::hash::{SEED, mix};
use crate::lists::main::main_list;
use crate::tables::TableModel;
use crate::tables::rule::{has_header, lays_out};

/// Elements with nothing of a page's structure.
const SKIPPED: &[&str] = &[
    "script", "style", "noscript", "template", "head", "title", "link", "meta", "base",
];

/// Elements that embed something drawn by its own rules, and what draws itself whatever it holds.
const OPAQUE: &[&str] = &[
    "svg", "iframe", "object", "embed", "canvas", "audio", "video", "picture", "math", "select",
];

/// Elements of running text, and what stands in a line of it: no level of a path.
const INLINE: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "font", "i", "ins",
    "kbd", "label", "mark", "q", "s", "samp", "small", "span", "strong", "sub", "sup", "time", "u",
    "var", "wbr", "br", "img", "source",
];

/// The tag paths of `page`, of what it shows, each once, as short hashes, in order.
pub fn tag_paths(page: &ParsedPage) -> Vec<u32> {
    let mut paths = BTreeSet::new();
    paths.insert("body".to_owned());
    if let Some(body) = page
        .html()
        .root_element()
        .child_elements()
        .find(|child| child.value().name() == "body")
    {
        collect(page, body, "body", &mut paths);
        let dom = Dom::build(page);
        if let Some(list) = main_list(&dom) {
            paths.insert(format!("{}/[list]", path_of(dom.node(list.container).el)));
            for &ix in list.items.iter().flatten() {
                let element = dom.node(ix).el;
                let own = format!("[item]/{}", element.value().name());
                collect(page, element, &own, &mut paths);
                paths.insert(own);
            }
        }
    }
    let mut hashes: Vec<u32> = paths.iter().map(|path| hash(path)).collect();
    hashes.sort_unstable();
    hashes.dedup();
    hashes
}

/// The tag paths under `root`, an element of `page`, from `start` down, into `paths`.
fn collect(page: &ParsedPage, root: ElementRef<'_>, start: &str, paths: &mut BTreeSet<String>) {
    let mut pending = vec![(root, start.to_owned())];
    while let Some((element, path)) = pending.pop() {
        for child in element.child_elements() {
            let tag = child.value().name();
            if SKIPPED.contains(&tag)
                || (!OPAQUE.contains(&tag) && !page.shows(Element::from(child)))
            {
                continue;
            }
            if INLINE.contains(&tag) {
                pending.push((child, path.clone()));
                continue;
            }
            if tag == "table"
                && let Some(model) = TableModel::of(page, child).filter(|model| !lays_out(model))
            {
                paths.insert(format!("{path}/{}", data_table_step(&model)));
                continue;
            }
            let own = format!("{path}/{tag}");
            if !OPAQUE.contains(&tag) {
                pending.push((child, own.clone()));
            }
            paths.insert(own);
        }
    }
}

/// A data table as one step: what it is, not what it holds.
fn data_table_step(table: &TableModel<'_>) -> String {
    let widest = table
        .rows()
        .map(|row| row.cells.iter().map(|cell| cell.columns).sum::<usize>())
        .max()
        .unwrap_or(0);
    let head = if has_header(table) { ", head" } else { "" };
    format!("table[{widest} columns{head}]")
}

/// The tag path from `<body>` to `element`, inline elements no level.
fn path_of(element: ElementRef<'_>) -> String {
    let mut steps = Vec::new();
    let mut at = Some(element);
    while let Some(here) = at.filter(|here| here.value().name() != "body") {
        let tag = here.value().name();
        if !INLINE.contains(&tag) {
            steps.push(tag);
        }
        at = here.parent().and_then(ElementRef::wrap);
    }
    steps.push("body");
    steps.reverse();
    steps.join("/")
}

/// A path's short hash: its bytes folded, eight at a time, the fold's high half kept.
fn hash(path: &str) -> u32 {
    let folded = path.as_bytes().chunks(8).fold(SEED, |h, chunk| {
        let mut word = [0u8; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        mix(h, u64::from_le_bytes(word))
    });
    let folded = mix(folded, path.len() as u64);
    (folded >> 32) as u32
}

#[cfg(test)]
#[path = "../../tests/unit/dom/kind.rs"]
mod tests;
