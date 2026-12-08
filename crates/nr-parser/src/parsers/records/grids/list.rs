//! What records asks of a data table besides the parsers' one rule ([`page_reading::lays_out`]), to
//! read it as a list of records.

use doc_markdown::ParsedPage;
use scraper::ElementRef;

use crate::page::RecordsTablesSeed;
use page_reading::{Cell, Row, TableModel, class_stem, holds_table, shown_below};

/// A data table read as a list, its rows by their places among the table's rows
/// ([`TableModel::rows`]).
#[derive(Debug)]
pub(crate) struct List {
    /// The row that names its columns.
    pub header: Option<usize>,
    /// Its records' rows: the rows out of `thead` that hold a cell.
    pub body: Vec<usize>,
    /// Its usual width: the columns most of its data rows span.
    pub width: usize,
}

/// The data table `table` read as a list of records by `seed`; none for one that is no list.
pub(crate) fn list_of(table: &TableModel<'_>, seed: &RecordsTablesSeed) -> Option<List> {
    // A table that holds one is no list: the inner one is read on its own.
    if holds_table(table.page, table.element) {
        return None;
    }
    let rows: Vec<&Row<'_>> = table.rows().collect();
    let is_th = |cell: &Cell<'_>| cell.element.value().name() == "th";
    let all_th = |at: usize| rows[at].cells.iter().all(is_th);
    let mut header = rows.iter().rposition(|row| row.head);
    let mut body: Vec<usize> = (0..rows.len())
        .filter(|&at| !rows[at].head && !rows[at].cells.is_empty())
        .collect();
    if header.is_none_or(|at| rows[at].cells.is_empty())
        && body.first().is_some_and(|&at| all_th(at))
    {
        header = Some(body.remove(0));
    }
    let header = header.filter(|&at| !rows[at].cells.is_empty());
    if header.is_some() {
        // Header rows repeated inside the body.
        body.retain(|&at| !all_th(at));
    }
    if body.len() < seed.least_rows {
        return None;
    }
    let widths: Vec<usize> = body
        .iter()
        .map(|&at| {
            rows[at]
                .cells
                .iter()
                .map(|cell| cell.columns.min(seed.most_colspan))
                .sum()
        })
        .collect();
    let width = mode(&widths)?;
    let consistent = widths.iter().filter(|&&w| w == width).count();
    if width < seed.least_columns
        || (consistent as f64) < seed.usual_width_share * widths.len() as f64
    {
        return None;
    }
    let cells: Vec<&Cell<'_>> = body.iter().flat_map(|&at| &rows[at].cells).collect();
    let block_cells = cells
        .iter()
        .filter(|cell| has_block_layout(table.page, cell.element, seed))
        .count();
    if block_cells as f64 > seed.most_block_cells_share * cells.len() as f64 {
        return None;
    }
    if header.is_none() {
        let signatures: Vec<_> = body
            .iter()
            .map(|&at| row_signature(rows[at], seed))
            .collect();
        let most = signatures
            .iter()
            .map(|s| signatures.iter().filter(|t| *t == s).count())
            .max()
            .unwrap_or(0);
        if (most as f64) < seed.alike_rows_share * signatures.len() as f64 {
            return None;
        }
    }
    Some(List {
        header,
        body,
        width,
    })
}

/// The most frequent value, the larger of two as frequent.
fn mode(values: &[usize]) -> Option<usize> {
    values
        .iter()
        .copied()
        .max_by_key(|v| (values.iter().filter(|w| *w == v).count(), *v))
}

/// Whether a cell holds a layout region instead of a value.
fn has_block_layout(page: &ParsedPage, cell: ElementRef<'_>, seed: &RecordsTablesSeed) -> bool {
    let named = |names: &[String], element: ElementRef<'_>| {
        let tag = element.value().name();
        names.iter().any(|name| name == tag)
    };
    shown_below(page, cell).any(|element| named(&seed.layout_tags, element))
        || shown_below(page, cell)
            .filter(|&element| named(&seed.cell_blocks, element))
            .count()
            > seed.most_cell_blocks
}

/// Structure of a row: per cell its tag, class stem and the columns it is counted spanning.
fn row_signature<'a>(row: &Row<'a>, seed: &RecordsTablesSeed) -> Vec<(&'a str, String, usize)> {
    row.cells
        .iter()
        .map(|cell| {
            (
                cell.element.value().name(),
                class_stem(cell.element.attr("class")),
                cell.columns.min(seed.most_colspan),
            )
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../../tests/unit/parsers/records/grids/list.rs"]
mod tests;
