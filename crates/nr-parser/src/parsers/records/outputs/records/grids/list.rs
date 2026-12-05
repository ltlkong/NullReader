//! What records asks of a data table besides the parsers' one rule ([`page_reading::lays_out`]), to
//! read it as a list of records.

use html_markdown::ParsedPage;
use scraper::ElementRef;

use page_reading::{Cell, Row, TableModel, class_stem, shown_children};

/// Data rows a list needs: one row is a key/value box, not a list.
const MIN_TABLE_ROWS: usize = 2;

/// Columns a list needs: a single column is a layout stack.
const MIN_TABLE_COLUMNS: usize = 2;

/// Share of data rows that must have the table's usual width.
const CONSISTENT_ROW_SHARE: f64 = 0.8;

/// Without a header, share of rows that must share one row structure.
const UNIFORM_ROW_SHARE: f64 = 0.8;

/// Most columns one cell is counted spanning in a row's width; larger values are layout tricks.
const MAX_COLSPAN: usize = 20;

/// Elements that make a cell a layout region rather than a value.
const LAYOUT_TAGS: &[&str] = &[
    "table", "ul", "ol", "dl", "form", "section", "article", "nav", "aside", "header", "footer",
];

/// Generic blocks a cell may contain before it counts as a layout region.
const MAX_CELL_BLOCKS: usize = 1;

/// Share of cells with block layout above which the table is no list.
const MAX_BLOCK_CELL_SHARE: f64 = 0.2;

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

/// The data table `table` read as a list of records; none for one that is no list.
pub(crate) fn list_of(table: &TableModel<'_>) -> Option<List> {
    if has_nested_table(table.page, table.element) {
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
    if body.len() < MIN_TABLE_ROWS {
        return None;
    }
    let widths: Vec<usize> = body
        .iter()
        .map(|&at| {
            rows[at]
                .cells
                .iter()
                .map(|cell| cell.columns.min(MAX_COLSPAN))
                .sum()
        })
        .collect();
    let width = mode(&widths)?;
    let consistent = widths.iter().filter(|&&w| w == width).count();
    if width < MIN_TABLE_COLUMNS || (consistent as f64) < CONSISTENT_ROW_SHARE * widths.len() as f64
    {
        return None;
    }
    let cells: Vec<&Cell<'_>> = body.iter().flat_map(|&at| &rows[at].cells).collect();
    let block_cells = cells
        .iter()
        .filter(|cell| has_block_layout(table.page, cell.element))
        .count();
    if block_cells as f64 > MAX_BLOCK_CELL_SHARE * cells.len() as f64 {
        return None;
    }
    if header.is_none() {
        let signatures: Vec<_> = body.iter().map(|&at| row_signature(rows[at])).collect();
        let most = signatures
            .iter()
            .map(|s| signatures.iter().filter(|t| *t == s).count())
            .max()
            .unwrap_or(0);
        if (most as f64) < UNIFORM_ROW_SHARE * signatures.len() as f64 {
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

/// Whether a table holds a table anywhere (the inner one is read on its own).
fn has_nested_table(page: &ParsedPage, table: ElementRef<'_>) -> bool {
    below(page, table).any(|element| element.value().name() == "table")
}

/// Whether a cell holds a layout region instead of a value.
fn has_block_layout(page: &ParsedPage, cell: ElementRef<'_>) -> bool {
    below(page, cell).any(|element| LAYOUT_TAGS.contains(&element.value().name()))
        || below(page, cell)
            .filter(|element| matches!(element.value().name(), "div" | "p"))
            .count()
            > MAX_CELL_BLOCKS
}

/// Structure of a row: per cell its tag, class stem and the columns it is counted spanning.
fn row_signature<'a>(row: &Row<'a>) -> Vec<(&'a str, String, usize)> {
    row.cells
        .iter()
        .map(|cell| {
            (
                cell.element.value().name(),
                class_stem(cell.element.attr("class")),
                cell.columns.min(MAX_COLSPAN),
            )
        })
        .collect()
}

/// The elements the page shows under an element, in no order.
fn below<'a>(
    page: &'a ParsedPage,
    element: ElementRef<'a>,
) -> impl Iterator<Item = ElementRef<'a>> {
    let mut left: Vec<ElementRef<'a>> = shown_children(page, element).collect();
    std::iter::from_fn(move || {
        let at = left.pop()?;
        left.extend(shown_children(page, at));
        Some(at)
    })
}

#[cfg(test)]
#[path = "../../../../../../tests/unit/parsers/records/outputs/records/grids/list.rs"]
mod tests;
