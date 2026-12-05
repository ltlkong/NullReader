//! The `tables` output's shape (JSON).

use serde::Serialize;

/// The `tables` output.
#[derive(Debug, Default, Serialize)]
pub(crate) struct TablesPart {
    pub tables: Vec<Table>,
}

/// A data table.
#[derive(Debug, Serialize)]
pub(crate) struct Table {
    pub kind: Kind,
    /// Its own caption (`caption`, `aria-label`, `aria-labelledby`); none for none.
    pub caption: Option<String>,
    /// The nearest heading before it on the page; none for none.
    pub heading: Option<String>,
    /// How many columns its grid has: those a cell the page shows starts in.
    pub columns: usize,
    /// How many rows at its top head its columns.
    pub header_rows: usize,
    /// How many columns at its left head the rows below its header rows.
    pub header_columns: usize,
    /// The cell of a data table this one is inside; none for one standing on its own.
    #[serde(rename = "in")]
    pub inside: Option<Place>,
    /// The rows it shows on its grid, as the HTML Standard's table model places the cells it shows.
    pub rows: Vec<Vec<Option<Slot>>>,
}

/// How a table is made.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    /// An HTML `table`.
    Html,
    /// An element ARIA makes a table (`role=table|grid|treegrid`).
    Aria,
}

/// A cell of a data table, by places from 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
pub(crate) struct Place {
    /// The table, by its place in `tables`.
    pub table: usize,
    pub row: usize,
    pub column: usize,
}

/// A place on a table's grid that a cell covers.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum Slot {
    /// The cell that starts at it, whole.
    Cell(Cell),
    /// A place a cell covers but does not start at.
    Spanned {
        /// The row and column, from 0 in the same `rows`, of the place the cell spanning into this
        /// one starts at and is given whole.
        spanned_from: [usize; 2],
    },
}

/// A table cell.
#[derive(Debug, Serialize)]
pub(crate) struct Cell {
    /// The text it shows, a line for each of its lines (`<br>`, blocks).
    pub text: String,
    /// Whether it heads its column or row (`th`, a cell in `thead`, `columnheader`, `rowheader`).
    pub header: bool,
    /// Its links, their text and absolute address.
    pub links: Vec<Link>,
    /// The data tables inside it, by their places in `tables`.
    pub tables: Vec<usize>,
}

/// A link in a table cell.
#[derive(Debug, Serialize)]
pub(crate) struct Link {
    pub text: String,
    pub url: String,
}

impl TablesPart {
    pub(crate) fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("the tables output is JSON")
    }
}
