//! HTML data tables read as lists of kind `table`.

mod list;

use std::collections::HashMap;

use doc_markdown::address::web_address;
use doc_markdown::{Element, ElementId};

use crate::page::RecordsSeed;
use crate::parsers::records::fields::Columns;
use crate::parsers::records::fields::naming::name_headers;
use crate::parsers::records::fields::slots::image_value;
use crate::parsers::records::shape::{Field, FieldKind, NamedBy, Record, Value};
use list::list_of;
use page_reading::{Context, Dom, Grid, Slot, TableModel, lays_out, visible_text};

/// A data table, as cell node indices (`None`: spanned or missing cell).
#[derive(Debug, Clone)]
pub(crate) struct Table {
    pub table: usize,
    pub header: Option<Vec<String>>,
    pub rows: Vec<Vec<Option<usize>>>,
    /// Row groups (`thead`/`tbody`/`tfoot`) holding the rows.
    pub groups: Vec<usize>,
}

impl Table {
    /// Visible text per row (for the list weight).
    pub(crate) fn row_texts(&self, dom: &Dom<'_>) -> Vec<usize> {
        self.rows
            .iter()
            .map(|r| r.iter().flatten().map(|&c| dom.node(c).text_len).sum())
            .collect()
    }
}

/// Every data table outside page chrome, read by `seed`.
pub(crate) fn find_tables(dom: &Dom<'_>, ctx: &Context, seed: &RecordsSeed) -> Vec<Table> {
    (0..dom.len())
        .filter(|&ix| dom.node(ix).tag == "table" && !ctx.excluded(ix))
        .filter_map(|ix| read_table(dom, ix, seed))
        .collect()
}

/// `table` read as a list of records by `seed`, or `None` for a layout table or a data table that
/// is no list.
pub(crate) fn read_table(dom: &Dom<'_>, table: usize, seed: &RecordsSeed) -> Option<Table> {
    let model = TableModel::of(dom.page(), dom.node(table).el)?;
    if lays_out(&model) {
        return None;
    }
    let read = list_of(&model, &seed.tables)?;
    let grid = Grid::of(&model);
    // The table's elements by their ids, to their indices.
    let indices: HashMap<ElementId, usize> = (table..dom.node(table).end)
        .map(|ix| (Element::from(dom.node(ix).el).id(), ix))
        .collect();
    let index = |element| indices.get(&Element::from(element).id()).copied();
    let header = read.header.map(|row| {
        // A spanning header names every column it spans.
        let mut names: Vec<String> = grid.rows[row]
            .iter()
            .map(|&slot| {
                grid.cell_of(slot)
                    .map_or_else(String::new, |cell| visible_text(dom.page(), cell.element))
            })
            .collect();
        names.resize(read.width, String::new());
        names
    });
    let rows = read
        .body
        .iter()
        .map(|&row| {
            let mut cells: Vec<Option<usize>> = grid.rows[row]
                .iter()
                .map(|slot| match slot {
                    Slot::Cell(cell) => index(cell.element),
                    Slot::Spanned { .. } | Slot::Empty => None,
                })
                .collect();
            cells.resize(read.width, None);
            cells
        })
        .collect();
    let groups = model
        .groups
        .iter()
        .filter_map(|group| group.element)
        .filter_map(index)
        .collect();
    Some(Table {
        table,
        header,
        rows,
        groups,
    })
}

/// Fields and records of a data table, read by `seed`.
pub(crate) fn from_table(
    dom: &Dom<'_>,
    table: &Table,
    seed: &RecordsSeed,
) -> (Vec<Field>, Vec<Record>) {
    let rows = &table.rows[..table.rows.len().min(seed.most_records)];
    let width = rows.first().map_or(0, Vec::len);
    let values: Vec<Vec<Option<Value>>> = (0..width)
        .map(|c| {
            rows.iter()
                .map(|r| r[c].and_then(|cell| cell_value(dom, cell, seed)))
                .collect()
        })
        .collect();
    let kinds: Vec<FieldKind> = values.iter().map(|col| majority_kind(col)).collect();
    let names = match &table.header {
        Some(header) => name_headers(header, seed),
        None => (1..=width)
            .map(|i| (format!("field_{i}"), NamedBy::Position))
            .collect(),
    };
    Columns {
        kinds,
        names,
        values,
        rows: rows.len(),
    }
    .finish(seed)
}

fn majority_kind(values: &[Option<Value>]) -> FieldKind {
    let kinds = [FieldKind::Text, FieldKind::Link, FieldKind::Image];
    kinds
        .into_iter()
        .max_by_key(|k| values.iter().flatten().filter(|v| v.kind() == *k).count())
        .unwrap_or(FieldKind::Text)
}

/// A cell is a link when it is one link and nothing else, an image when it shows only an image,
/// otherwise its text.
fn cell_value(dom: &Dom<'_>, cell: usize, seed: &RecordsSeed) -> Option<Value> {
    let node = dom.node(cell);
    let text = visible_text(dom.page(), node.el);
    let below = cell + 1..node.end;
    let links: Vec<usize> = below.clone().filter(|&d| dom.node(d).tag == "a").collect();
    if let [a] = links[..]
        && let Some(url) = dom
            .node(a)
            .el
            .value()
            .attr("href")
            .and_then(|href| web_address(href, dom.base()))
            .map(String::from)
    {
        let link_text = visible_text(dom.page(), dom.node(a).el);
        if link_text == text {
            return Some(Value::Link { text, url });
        }
    }
    if text.is_empty() {
        return below
            .clone()
            .find(|&d| dom.node(d).tag == "img")
            .and_then(|img| image_value(dom, img, seed));
    }
    Some(Value::Text(text))
}

#[cfg(test)]
#[path = "../../../../tests/unit/parsers/records/grids/mod.rs"]
mod tests;
