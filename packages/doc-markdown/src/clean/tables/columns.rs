//! Which rows and columns of a cleaned GFM table carry distinct content.

use super::grid::starting;
use super::parts::column_span_of;
use super::read::{Cell, Read};
use super::shows;
use crate::tree::{Id, NONE, Tree};

type Row = Vec<Vec<Id>>;

pub(super) fn keep(
    tree: &Tree<'_>,
    read: &Read<'_>,
    cells: &[Vec<Id>],
    header: Row,
    mut body: Vec<Row>,
) -> (Row, Vec<Row>) {
    let mut kept: Vec<usize> = Vec::new();
    let title_rows = read.title_rows();
    for at in 0..header.len() {
        let headed = shows(tree, &header[at]);
        if !headed && !body.iter().any(|row| shows(tree, &row[at])) {
            continue;
        }
        if headed
            && let Some(&previous) = kept.last()
            && shows(tree, &header[previous])
            && alternate_column(tree, read, cells, title_rows, previous, at)
        {
            continue;
        }
        kept.push(at);
    }
    if kept.is_empty() {
        return (header, body);
    }
    body.retain(|row| row.iter().any(|cell| shows(tree, cell)));
    if kept.len() == header.len() {
        return (header, body);
    }
    let keep_columns = |row: Row| -> Row {
        let mut wanted = kept.iter().copied().peekable();
        row.into_iter()
            .enumerate()
            .filter_map(|(at, cell)| wanted.next_if_eq(&at).map(|_| cell))
            .collect()
    };
    (
        keep_columns(header),
        body.into_iter().map(keep_columns).collect(),
    )
}

/// Responsive variants can leave two columns of the same data, with different spans. Require
/// matching independent cells throughout the table, including the header and at least two data
/// rows. Equal values in ordinary columns and shared spanning cells do not establish a variant.
fn alternate_column(
    tree: &Tree<'_>,
    read: &Read<'_>,
    cells: &[Vec<Id>],
    title_rows: usize,
    previous: usize,
    current: usize,
) -> bool {
    let grid = &read.grid;
    if grid.rows.len().saturating_sub(read.header_rows) < 2 || title_rows == read.header_rows {
        return false;
    }
    let mut headers = 0;
    let mut data = 0;
    for (at, row) in grid.rows.iter().enumerate().skip(title_rows) {
        let (left, right) = (row[previous], row[current]);
        // A shared spanning cell is kept where it starts.
        if left.map(|slot| slot.cell) == right.map(|slot| slot.cell) {
            continue;
        }
        let (Some(left), Some(right)) = (starting(left), starting(right)) else {
            return false;
        };
        let (first, second) = (&grid.cells[left], &grid.cells[right]);
        if first.heads != second.heads
            || !different_spans(first, second)
            || !shows(tree, &cells[left])
            || !same_nodes(tree, &cells[left], &cells[right])
        {
            return false;
        }
        if at < read.header_rows {
            headers += 1;
        } else {
            data += 1;
        }
    }
    headers > 0 && data >= 2
}

fn different_spans(first: &Cell<'_>, second: &Cell<'_>) -> bool {
    let ([first], [second]) = (first.elements.as_slice(), second.elements.as_slice()) else {
        return false;
    };
    let (Some(first), Some(second)) = (first.value().as_element(), second.value().as_element())
    else {
        return false;
    };
    first.attr("headers") == second.attr("headers")
        && column_span_of(first) != column_span_of(second)
}

/// Compare the cleaned content, retaining differences in formatting, link targets and images.
fn same_nodes(tree: &Tree<'_>, left: &[Id], right: &[Id]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut pending: Vec<_> = left.iter().copied().zip(right.iter().copied()).collect();
    while let Some((left, right)) = pending.pop() {
        let (left, right) = (tree.get(left), tree.get(right));
        if left.kind != right.kind {
            return false;
        }
        let (mut left, mut right) = (left.first, right.first);
        while left != NONE && right != NONE {
            pending.push((left, right));
            (left, right) = (tree.get(left).next, tree.get(right).next);
        }
        if left != right {
            return false;
        }
    }
    true
}
