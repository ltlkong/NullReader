//! How many top rows head the columns and how many left columns head the rows, reading a spanned
//! slot as its cell.

use page_reading::{Grid, Heads};

/// The rows at the top of `grid` that head its columns, and the columns at the left of the rows
/// below them that head those rows.
pub(crate) fn counts(grid: &Grid<'_, '_>) -> (usize, usize) {
    let mut rows = 0;
    while rows < grid.rows.len() && heads_columns(grid, rows) {
        rows += 1;
    }
    let body = &grid.rows[rows..];
    let mut columns = 0;
    while columns < grid.columns
        && !body.is_empty()
        && body.iter().all(|row| {
            grid.cell_of(row[columns])
                .is_some_and(|cell| cell.heads == Some(Heads::Row))
        })
    {
        columns += 1;
    }
    (rows, columns)
}

/// Whether the row at `at` heads the columns.
fn heads_columns(grid: &Grid<'_, '_>, at: usize) -> bool {
    let mut row = at;
    loop {
        let Some(slots) = grid.rows.get(row) else {
            return false;
        };
        let present: Vec<_> = slots
            .iter()
            .filter_map(|&slot| grid.cell_of(slot))
            .collect();
        if !present.iter().any(|cell| cell.heads == Some(Heads::Column))
            || present.iter().any(|cell| cell.heads.is_none())
        {
            return false;
        }
        if (row == at && at == 0) || !spans_every_column(grid, row) {
            return true;
        }
        row += 1;
    }
}

/// Whether a row is one cell over every column of several.
fn spans_every_column(grid: &Grid<'_, '_>, at: usize) -> bool {
    let slots = &grid.rows[at];
    let first = slots.first().and_then(|&slot| grid.cell_of(slot));
    slots.len() > 1
        && slots.iter().all(|&slot| match (grid.cell_of(slot), first) {
            (Some(cell), Some(first)) => std::ptr::eq(cell, first),
            (None, None) => true,
            _ => false,
        })
}
