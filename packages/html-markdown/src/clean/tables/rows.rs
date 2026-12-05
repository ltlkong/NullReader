//! The items a table with no header lays out a row or a few at a time.

use super::grid;
use super::read::Read;

/// The fewest items a table must lay out in several rows to be read as a list of them.
const LEAST_ITEMS: usize = 2;

/// The most cells a row of an item shows: a news list's title row shows two, its row under it one.
const ITEM_ROW_MOST_CELLS: usize = 3;

/// The most digits of a cell that numbers its row as an item (`123456.`).
const NUMBER_MOST_DIGITS: usize = 6;

/// The most characters of a cell read for its item's number.
pub(super) const NUMBER_MOST_CHARACTERS: usize = 8;

/// One item: its number where every item is numbered by its first cell, and the cells that show
/// something of each of its rows.
pub(super) struct Item {
    pub(super) number: Option<u32>,
    pub(super) rows: Vec<Vec<usize>>,
}

/// A part of a table read as items: an item, or a row in no item as its cells.
pub(super) enum Part {
    Item(Item),
    Row(Vec<usize>),
}

/// A table read as items.
pub(super) struct Items {
    pub(super) parts: Vec<Part>,
    /// Whether every item is numbered by its first cell: the list's own numbers.
    pub(super) ordered: bool,
}

/// What the items are read by: whether a cell shows anything, and its words when they are few.
pub(super) trait CellReading {
    fn shows(&mut self, cell: usize) -> bool;
    fn words_of(&mut self, cell: usize) -> String;
}

/// The number a cell's words give its row: a whole number, then an optional `.` or `)`.
fn number_of(words: &str) -> Option<u32> {
    let digits = words.strip_suffix(['.', ')']).unwrap_or(words);
    (!digits.is_empty()
        && digits.len() <= NUMBER_MOST_DIGITS
        && digits.bytes().all(|b| b.is_ascii_digit()))
    .then(|| digits.parse().expect("digits"))
}

/// The items a table lays out in rows, or none for a table with a header, one with a row showing
/// more than `ITEM_ROW_MOST_CELLS` cells, or one where fewer than `LEAST_ITEMS` items, or not most
/// of them, run over several rows.
pub(super) fn items_of(read: &Read<'_>, cells: &mut dyn CellReading) -> Option<Items> {
    struct Open {
        first: usize,
        rows: Vec<Vec<usize>>,
    }

    enum Found {
        Item(Open),
        Row(Vec<usize>),
    }

    if read.is_headed() {
        return None;
    }
    let mut parts: Vec<Found> = Vec::new();
    let mut open: Option<usize> = None;
    for slots in &read.grid.rows {
        let mut shown = Vec::new();
        for (column, &slot) in slots.iter().enumerate() {
            if let Some(cell) = grid::starting(slot)
                && cells.shows(cell)
            {
                shown.push((cell, column));
            }
        }
        if shown.len() > ITEM_ROW_MOST_CELLS {
            return None;
        }
        let Some(&(first, column)) = shown.first() else {
            open = None;
            continue;
        };
        let cells: Vec<usize> = shown.iter().map(|&(cell, _)| cell).collect();
        if column == 0 {
            open = Some(parts.len());
            parts.push(Found::Item(Open {
                first,
                rows: vec![cells],
            }));
        } else if let Some(Found::Item(item)) = open.map(|at| &mut parts[at]) {
            item.rows.push(cells);
        } else {
            parts.push(Found::Row(cells));
        }
    }
    let items: Vec<&Open> = parts
        .iter()
        .filter_map(|part| match part {
            Found::Item(item) => Some(item),
            Found::Row(_) => None,
        })
        .collect();
    let several_rows = items.iter().filter(|item| item.rows.len() > 1).count();
    if several_rows < LEAST_ITEMS || several_rows * 2 < items.len() {
        return None;
    }
    let numbers: Vec<Option<u32>> = items
        .iter()
        .map(|item| number_of(cells.words_of(item.first).trim()))
        .collect();
    let ordered = numbers.iter().all(Option::is_some);
    let mut numbers = numbers.into_iter();
    let parts = parts
        .into_iter()
        .map(|part| match part {
            Found::Row(cells) => Part::Row(cells),
            Found::Item(Open { first, mut rows }) => {
                let number = numbers.next().flatten().filter(|_| ordered);
                if ordered {
                    rows[0].retain(|&cell| cell != first);
                }
                Part::Item(Item { number, rows })
            }
        })
        .collect();
    Some(Items { parts, ordered })
}
