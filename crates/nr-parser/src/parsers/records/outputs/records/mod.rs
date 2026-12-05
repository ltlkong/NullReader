//! `records`: the page's repeated items read as rows, with no per-site selectors.

pub(crate) mod fields;
pub(crate) mod grids;
pub(crate) mod shape;

/// Pages for the records parser's tests, parsed as it reads them.
#[cfg(test)]
#[path = "../../../../../tests/support/parsers/records/outputs/records/mod.rs"]
pub(crate) mod sample;

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/records/outputs/records/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../../../tests/live/parsers/records/outputs/records/mod.rs"]
mod live;

use std::collections::HashSet;

use crate::{LeavingOut, ParseError, Stop};

use page_reading::{Candidate, Context, Dom, PathSets, Source, choose, item_lists};
use shape::{List, ListKind, RecordsDoc};

/// The records document for a parsed page, of which the page side leaves out `leaving`.
pub(crate) fn build(
    dom: &Dom<'_>,
    leaving: &LeavingOut,
    stop: &Stop,
) -> Result<RecordsDoc, ParseError> {
    if dom.is_empty() {
        return Ok(RecordsDoc::default());
    }
    let paths = PathSets::compute(dom);
    stop.check()?;
    let mut side = leaving.side(dom.page());
    let ctx = Context::new(dom, &mut side);
    stop.check()?;
    let tables = grids::find_tables(dom, &ctx);
    stop.check()?;
    // Rows of data tables are read by the table reader, not as items.
    let table_parts: HashSet<usize> = tables
        .iter()
        .flat_map(|t| std::iter::once(t.table).chain(t.groups.iter().copied()))
        .collect();

    let mut candidates: Vec<Candidate<grids::Table>> =
        item_lists(dom, &paths, &ctx, &side, &table_parts)
            .into_iter()
            .map(|list| Candidate::items(dom, list))
            .collect();
    candidates.extend(
        tables
            .into_iter()
            .map(|t| Candidate::table(dom, t.table, t.row_texts(dom), t)),
    );
    stop.check()?;

    let chosen = choose(candidates);
    stop.check()?;
    let lists = chosen
        .into_iter()
        .filter_map(|c| {
            let (path, kind, (fields, records)) = match c.source {
                Source::Items(list) => (
                    dom.readable_path(list.container),
                    ListKind::Items,
                    fields::from_items(dom, &list.items),
                ),
                Source::Table(table) => (
                    dom.readable_path(table.table),
                    ListKind::Table,
                    grids::from_table(dom, &table),
                ),
            };
            (!fields.is_empty()).then_some(List {
                path,
                kind,
                fields,
                records,
            })
        })
        .collect();
    Ok(RecordsDoc { lists })
}
