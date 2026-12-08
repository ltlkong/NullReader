//! The `records` parser: a page's repeated items read as rows, with no per-site selectors and no
//! LLM.

mod fields;
mod grids;
mod names;
mod shape;

/// Pages for the records parser's tests, parsed as it reads them.
#[cfg(test)]
#[path = "../../../tests/support/parsers/records/mod.rs"]
mod sample;

#[cfg(test)]
#[path = "../../../tests/unit/parsers/records/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/live/parsers/records/mod.rs"]
mod live;

use std::collections::HashSet;

use async_trait::async_trait;
use nr_shared::model::FormatSpec;
use page_reading::{Candidate, Context, Dom, PathSets, Source, choose, item_lists};

use self::shape::{List, ListKind, RecordsDoc};
use crate::parsers::page::{PAGE, page_json, page_of};
use crate::{Document, DocumentPage, Makes, OnePage, Outputs, ParseError, Parser, Stop};

/// JSON: the page's repeated items read as lists of records with named fields.
pub(crate) const RECORDS: FormatSpec = FormatSpec::new("records", "json", "application/json", true);

const MAKES: &[Makes] = &[Makes {
    format: RECORDS,
    of: PAGE,
}];

pub(crate) struct RecordsParser;

#[async_trait]
impl Parser for RecordsParser {
    fn makes(&self) -> &'static [Makes] {
        MAKES
    }

    /// The records of the page, read on its thread, with what the page side leaves out of it.
    async fn convert(
        &self,
        doc: Document,
        page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let page = page_of(page)?;
        let pages = doc.pages;
        page_json("records", &RECORDS, &page, out, move |page| {
            let (parsed, stop) = (page.parsed()?, page.stop());
            let (dom, paths) = page.dom()?;
            let leaving = pages.leaving_out(parsed.url());
            let records = build(dom, paths, &mut leaving.page(parsed), stop)?;
            let url = parsed.url().map_or("", url::Url::as_str);
            tracing::debug!(url, lists = records.lists.len(), "records extracted");
            Ok(records.to_json())
        })
        .await
    }
}

/// The records document of a page indexed (`dom`, its tag paths `paths`), of which its page side
/// `one` leaves out what is no content, read by the page side's records seed.
fn build(
    dom: &Dom<'_>,
    paths: &PathSets,
    one: &mut OnePage<'_>,
    stop: &Stop,
) -> Result<RecordsDoc, ParseError> {
    if dom.is_empty() {
        return Ok(RecordsDoc::default());
    }
    let seed = one.records();
    let ctx = Context::new(dom, one);
    stop.check()?;
    let tables = grids::find_tables(dom, &ctx, seed);
    stop.check()?;
    // Rows of data tables are read by the table reader, not as items.
    let table_parts: HashSet<usize> = tables
        .iter()
        .flat_map(|t| std::iter::once(t.table).chain(t.groups.iter().copied()))
        .collect();

    let mut candidates: Vec<Candidate<grids::Table>> =
        item_lists(dom, paths, &ctx, one, &table_parts)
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
                    fields::from_items(dom, &list.items, seed),
                ),
                Source::Table(table) => (
                    dom.readable_path(table.table),
                    ListKind::Table,
                    grids::from_table(dom, &table, seed),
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
