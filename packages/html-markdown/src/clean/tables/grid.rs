//! A table's shown cells laid on its grid per the HTML table model.

/// A cell as its row lists it: what it is, and how many columns and rows it spans (each at least
/// 1).
pub(super) struct Placed<V> {
    pub(super) value: V,
    pub(super) columns: usize,
    pub(super) rows: usize,
}

/// A slot of the grid a cell covers: the cell, and whether it starts there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Slot {
    pub(super) cell: usize,
    pub(super) starts: bool,
}

/// A table's grid: its cells, and its rows of slots, each as wide as the grid, a slot no cell
/// covers none.
pub(super) struct Grid<V> {
    pub(super) cells: Vec<V>,
    pub(super) rows: Vec<Vec<Option<Slot>>>,
    pub(super) columns: usize,
}

impl<V> Grid<V> {
    /// The cell a slot holds: the one starting at it, or the one spanning into it.
    pub(super) fn cell(&self, slot: Option<Slot>) -> Option<&V> {
        slot.map(|slot| &self.cells[slot.cell])
    }
}

/// The cell that starts at a slot; none for a slot a span covers or no cell fills.
pub(super) fn starting(slot: Option<Slot>) -> Option<usize> {
    slot.filter(|slot| slot.starts).map(|slot| slot.cell)
}

/// A cell placed: the row and column it starts at, those past it.
struct Anchored {
    row: usize,
    column: usize,
    end_row: usize,
    end_column: usize,
}

/// The rows of a table laid on its grid, given in its row groups.
pub(super) fn grid_of<V>(groups: Vec<Vec<Vec<Placed<V>>>>) -> Grid<V> {
    let mut cells = Vec::new();
    let mut anchored: Vec<Anchored> = Vec::new();
    let mut row_count = 0;
    for group in groups {
        let end_of_group = row_count + group.len();
        let mut downward: Vec<usize> = Vec::new();
        for (offset, row) in group.into_iter().enumerate() {
            let at = row_count + offset;
            downward.retain(|&cell| anchored[cell].end_row > at);
            let mut taken: Vec<&Anchored> = downward.iter().map(|&cell| &anchored[cell]).collect();
            taken.sort_by_key(|span| span.column);
            let mut next = 0;
            let mut column = 0;
            let mut placed = Vec::with_capacity(row.len());
            for cell in row {
                // Every span taken starting at or before the column moves it past its end.
                while let Some(span) = taken.get(next).filter(|span| span.column <= column) {
                    column = column.max(span.end_column);
                    next += 1;
                }
                let end_column = column + cell.columns;
                placed.push(Anchored {
                    row: at,
                    column,
                    end_row: (at + cell.rows).min(end_of_group),
                    end_column,
                });
                cells.push(cell.value);
                column = end_column;
            }
            for cell in placed {
                if cell.end_row > at + 1 {
                    downward.push(anchored.len());
                }
                anchored.push(cell);
            }
        }
        row_count = end_of_group;
    }
    let mut columns: Vec<usize> = anchored.iter().map(|cell| cell.column).collect();
    columns.sort_unstable();
    columns.dedup();
    let mut rows = vec![vec![None; columns.len()]; row_count];
    for (index, cell) in anchored.iter().enumerate() {
        let first = columns.partition_point(|&column| column < cell.column);
        let end = columns.partition_point(|&column| column < cell.end_column);
        for (row, slots) in rows
            .iter_mut()
            .enumerate()
            .take(cell.end_row)
            .skip(cell.row)
        {
            for (at, slot) in slots.iter_mut().enumerate().take(end).skip(first) {
                if slot.is_none() {
                    *slot = Some(Slot {
                        cell: index,
                        starts: row == cell.row && at == first,
                    });
                }
            }
        }
    }
    Grid {
        cells,
        columns: columns.len(),
        rows,
    }
}
