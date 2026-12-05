//! A page's lists and its main list.

pub(crate) mod choose;
pub(crate) mod filter;

use std::collections::HashSet;
use std::hash::BuildHasher;

use html_markdown::{Element, Reason};

use self::choose::{Candidate, MIN_ITEMS, Source};
use self::filter::Context;
use crate::dom::Dom;
use crate::dom::paths::PathSets;
use crate::lists::find_runs;
use crate::lists::join::{self, ItemList};
use crate::tables::TableModel;
use crate::tables::rule::lays_out;

/// What the caller tells of a page apart from its markup.
pub trait PageSide {
    /// Why the page leaves `element` out, if it does.
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason>;

    /// Whether `label`, a link's words trimmed and lower-case, leads to the next or the previous
    /// page.
    fn is_pager_label(&self, label: &str) -> bool;
}

/// A page read by its markup alone: nothing left out, no pager's words.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MarkupAlone;

impl PageSide for MarkupAlone {
    fn leave_out(&mut self, _: Element<'_>) -> Option<Reason> {
        None
    }

    fn is_pager_label(&self, _: &str) -> bool {
        false
    }
}

/// The page's item lists that may be data.
pub fn item_lists(
    dom: &Dom<'_>,
    paths: &PathSets,
    context: &Context,
    side: &dyn PageSide,
    set_apart: &HashSet<usize, impl BuildHasher>,
) -> Vec<ItemList> {
    let runs = find_runs(dom, paths);
    let wrappers = join::wrappers(dom, &runs);
    join::join(dom, paths, runs)
        .into_iter()
        .filter(|list| {
            list.items.len() >= MIN_ITEMS
                && !context.excluded(list.container)
                && !list
                    .parents
                    .iter()
                    .any(|p| context.excluded(*p) || set_apart.contains(p))
                && !join::is_wrapper_list(list, &wrappers)
                && !filter::is_empty(dom, &list.items)
                && !filter::is_running_text(dom, &list.items)
                && !filter::is_pagination(dom, &list.items, side)
        })
        .collect()
}

/// The page's main list, read by its markup alone ([`MarkupAlone`]).
pub(crate) fn main_list(dom: &Dom<'_>) -> Option<ItemList> {
    let mut side = MarkupAlone;
    let context = Context::new(dom, &mut side);
    let paths = PathSets::compute(dom);
    let mut set_apart = HashSet::new();
    for table in (0..dom.len()).filter(|&ix| dom.node(ix).tag == "table" && !context.excluded(ix)) {
        if TableModel::of(dom.page(), dom.node(table).el).is_none_or(|model| lays_out(&model)) {
            continue;
        }
        set_apart.extend(table..dom.node(table).end);
    }
    let candidates: Vec<Candidate<()>> = item_lists(dom, &paths, &context, &side, &set_apart)
        .into_iter()
        .map(|list| Candidate::items(dom, list))
        .collect();
    choose::choose(candidates)
        .into_iter()
        .find_map(|chosen| match chosen.source {
            Source::Items(list) => Some(list),
            Source::Table(()) => None,
        })
}

#[cfg(test)]
#[path = "../../../tests/unit/lists/main/mod.rs"]
mod tests;
