//! A table read on its grid (grid.rs).

use ego_tree::NodeRef;
use scraper::Node;

use super::grid::{Grid, Slot};
use crate::text::holds_words;

/// What a cell heads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Heads {
    Column,
    Row,
    /// Nothing: a data cell.
    Nothing,
}

/// A cell of a table: the elements that hold it, and what it heads.
pub(super) struct Cell<'a> {
    pub(super) elements: Vec<NodeRef<'a, Node>>,
    pub(super) heads: Heads,
}

/// A placeholder can leave a table's top-left corner blank, including in rows it spans.
pub(super) fn blank_cell(element: NodeRef<'_, Node>) -> bool {
    element.children().all(|child| match child.value() {
        Node::Text(text) => !holds_words(&text.text),
        Node::Comment(_) => true,
        _ => false,
    })
}

/// A table read on its grid.
pub(super) struct Read<'a> {
    pub(super) grid: Grid<Cell<'a>>,
    /// How many rows at its top head its columns.
    pub(super) header_rows: usize,
    /// How many columns at its left head the rows below its header rows.
    pub(super) header_columns: usize,
}

impl<'a> Read<'a> {
    /// A grid read: its header rows and columns counted.
    pub(super) fn of(grid: Grid<Cell<'a>>) -> Self {
        let mut header_rows = 0;
        while header_rows < grid.rows.len() && heads_columns(&grid, header_rows) {
            header_rows += 1;
        }
        let body = &grid.rows[header_rows..];
        let heads_row_at = |row: &[Option<Slot>], column: usize| {
            grid.cell(row[column])
                .is_some_and(|cell| cell.heads == Heads::Row)
        };
        let mut header_columns = 0;
        while header_columns < grid.columns
            && !body.is_empty()
            && body.iter().all(|row| heads_row_at(row, header_columns))
        {
            header_columns += 1;
        }
        Self {
            grid,
            header_rows,
            header_columns,
        }
    }

    /// Whether anything heads its rows or columns.
    pub(super) fn is_headed(&self) -> bool {
        self.header_rows > 0 || self.header_columns > 0
    }

    /// How many rows at its top are its title, one after another.
    pub(super) fn title_rows(&self) -> usize {
        let mut count = 0;
        while count < self.header_rows && spans_every_column(&self.grid, count) {
            count += 1;
        }
        count
    }

    /// The header cells over each column, top to bottom, each once.
    pub(super) fn column_headers(&self) -> Vec<Vec<usize>> {
        let header = &self.grid.rows[self.title_rows()..self.header_rows];
        (0..self.grid.columns)
            .map(|column| {
                let mut cells: Vec<usize> = Vec::new();
                for row in header {
                    if let Some(slot) = row[column]
                        && !cells.contains(&slot.cell)
                    {
                        cells.push(slot.cell);
                    }
                }
                cells
            })
            .collect()
    }
}

/// Whether a grid's row is one cell over every column of several.
fn spans_every_column<V>(grid: &Grid<V>, at: usize) -> bool {
    let slots = &grid.rows[at];
    slots.len() > 1
        && slots.iter().all(|slot| {
            slot.is_some() && slot.map(|slot| slot.cell) == slots[0].map(|slot| slot.cell)
        })
}

/// Whether a grid's row heads the columns.
fn heads_columns(grid: &Grid<Cell<'_>>, at: usize) -> bool {
    let mut row = at;
    loop {
        let mut present = grid.rows[row].iter().filter_map(|&slot| grid.cell(slot));
        let mut any_column = false;
        let all_head = present.all(|cell| {
            if cell.heads == Heads::Nothing {
                return !any_column && cell.elements.iter().copied().all(blank_cell);
            }
            any_column |= cell.heads == Heads::Column;
            true
        });
        if !all_head || !any_column {
            return false;
        }
        if row == 0 || !spans_every_column(grid, row) {
            return true;
        }
        row += 1;
        if row == grid.rows.len() {
            return false;
        }
    }
}
