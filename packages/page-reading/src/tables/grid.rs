//! A table's cells laid on its grid per the HTML table model.

use super::{Cell, TableModel};

/// A slot of the grid.
#[derive(Clone, Copy, Debug)]
pub enum Slot<'m, 'a> {
    /// The cell that starts at it.
    Cell(&'m Cell<'a>),
    /// A slot a cell covers but does not start at.
    Spanned {
        /// The row it starts at.
        row: usize,
        /// The column it starts at.
        column: usize,
    },
    /// One no cell covers.
    Empty,
}

/// A table's rows on its grid, each as wide as the grid.
#[derive(Debug)]
pub struct Grid<'m, 'a> {
    /// Its rows, one for each row of the table, in order.
    pub rows: Vec<Vec<Slot<'m, 'a>>>,
    /// How many columns it has: those a cell starts in.
    pub columns: usize,
}

/// A cell placed on the grid: the row and column it starts at, the row and column past it.
struct Placed<'m, 'a> {
    cell: &'m Cell<'a>,
    row: usize,
    column: usize,
    end_row: usize,
    end_column: usize,
}

impl<'m, 'a> Grid<'m, 'a> {
    /// The rows of `table` laid on its grid (the module's rule).
    pub fn of(table: &'m TableModel<'a>) -> Self {
        let mut placed: Vec<Placed<'m, 'a>> = Vec::new();
        let mut row_count = 0;
        for group in &table.groups {
            let end_of_group = row_count + group.rows.len();
            // The cells spanning down into the row placed next.
            let mut downward: Vec<usize> = Vec::new();
            for (offset, row) in group.rows.iter().enumerate() {
                let at_row = row_count + offset;
                downward.retain(|&at| placed[at].end_row > at_row);
                let mut taken = downward.clone();
                taken.sort_by_key(|&at| placed[at].column);
                let mut next = 0;
                let mut column = 0;
                for cell in &row.cells {
                    // Every taken span starting at or before the column moves it past its end.
                    while let Some(&span) = taken.get(next) {
                        if placed[span].column > column {
                            break;
                        }
                        column = column.max(placed[span].end_column);
                        next += 1;
                    }
                    let end_row = (at_row + cell.rows).min(end_of_group);
                    let end_column = column + cell.columns;
                    placed.push(Placed {
                        cell,
                        row: at_row,
                        column,
                        end_row,
                        end_column,
                    });
                    if end_row > at_row + 1 {
                        downward.push(placed.len() - 1);
                    }
                    column = end_column;
                }
            }
            row_count = end_of_group;
        }
        Self::slots(&placed, row_count)
    }

    /// The grid's slots of the placed cells, the columns no cell starts in left out.
    fn slots(placed: &[Placed<'m, 'a>], row_count: usize) -> Self {
        let mut columns: Vec<usize> = placed.iter().map(|cell| cell.column).collect();
        columns.sort_unstable();
        columns.dedup();
        let mut rows: Vec<Vec<Option<Slot<'m, 'a>>>> = vec![vec![None; columns.len()]; row_count];
        for cell in placed {
            let first = columns.partition_point(|&column| column < cell.column);
            let end = first + columns[first..].partition_point(|&column| column < cell.end_column);
            for (row, slots) in rows
                .iter_mut()
                .enumerate()
                .take(cell.end_row)
                .skip(cell.row)
            {
                for (at, slot) in slots.iter_mut().enumerate().take(end).skip(first) {
                    slot.get_or_insert(if row == cell.row && at == first {
                        Slot::Cell(cell.cell)
                    } else {
                        Slot::Spanned {
                            row: cell.row,
                            column: first,
                        }
                    });
                }
            }
        }
        Self {
            rows: rows
                .into_iter()
                .map(|slots| {
                    slots
                        .into_iter()
                        .map(|slot| slot.unwrap_or(Slot::Empty))
                        .collect()
                })
                .collect(),
            columns: columns.len(),
        }
    }

    /// The cell a slot holds: the one starting at it, or the one spanning into it.
    pub fn cell_of(&self, slot: Slot<'m, 'a>) -> Option<&'m Cell<'a>> {
        match slot {
            Slot::Cell(cell) => Some(cell),
            Slot::Spanned { row, column } => match self.rows[row][column] {
                Slot::Cell(cell) => Some(cell),
                _ => None,
            },
            Slot::Empty => None,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/tables/grid.rs"]
mod tests;
