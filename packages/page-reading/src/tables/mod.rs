//! A table per the HTML table model, from the rows and cells the page shows.

pub(crate) mod grid;
pub(crate) mod rule;

use html_markdown::ParsedPage;
use scraper::ElementRef;

use crate::dom::elements::is_html_named;
use crate::dom::shown::shown_children;

/// The most columns a cell spans (the HTML Standard clamps `colspan` to 1000).
const MOST_COLUMN_SPAN: usize = 1000;

/// The most rows a cell spans (the HTML Standard clamps `rowspan` to 65534).
const MOST_ROW_SPAN: usize = 65_534;

/// The ARIA roles of a table.
const TABLE_ROLES: &[&str] = &["table", "grid", "treegrid"];

/// The ARIA roles of a table's row.
const ROW_ROLE: &str = "row";

/// The ARIA roles of a table's cells, each with what it heads.
const CELL_ROLES: &[(&str, Option<Heads>)] = &[
    ("columnheader", Some(Heads::Column)),
    ("rowheader", Some(Heads::Row)),
    ("cell", None),
    ("gridcell", None),
];

/// The roles the reading of tables knows, of a role attribute's tokens.
const KNOWN_ROLES: &[&str] = &[
    "table",
    "grid",
    "treegrid",
    "rowgroup",
    "row",
    "columnheader",
    "rowheader",
    "cell",
    "gridcell",
    "presentation",
    "none",
];

/// How a table is made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// An HTML `table`.
    Html,
    /// An element ARIA makes a table.
    Aria,
}

/// What a cell heads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Heads {
    /// Its column.
    Column,
    /// Its row.
    Row,
}

/// A table's rows in their row groups.
#[derive(Debug)]
pub struct TableModel<'a> {
    /// The page it stands in.
    pub page: &'a ParsedPage,
    /// The table's element.
    pub element: ElementRef<'a>,
    /// What makes it a table.
    pub kind: Kind,
    /// Its row groups, in order.
    pub groups: Vec<Group<'a>>,
}

/// A row group: a `thead`, `tbody` or `tfoot`, or a run of rows right in the table.
#[derive(Debug)]
pub struct Group<'a> {
    /// The group's element; none for a run of rows right in the table.
    pub element: Option<ElementRef<'a>>,
    /// Its rows, in order.
    pub rows: Vec<Row<'a>>,
}

/// A row's cells, in order.
#[derive(Debug)]
pub struct Row<'a> {
    /// Whether it stands in a `thead`.
    pub head: bool,
    /// Its cells, in order.
    pub cells: Vec<Cell<'a>>,
}

/// A cell as its row lists it.
#[derive(Debug)]
pub struct Cell<'a> {
    /// The cell's element.
    pub element: ElementRef<'a>,
    /// The columns it spans, at least 1.
    pub columns: usize,
    /// The rows it spans, at least 1 (the grid cuts a span at its group's last row).
    pub rows: usize,
    /// What it heads; none for a data cell.
    pub heads: Option<Heads>,
}

impl<'a> TableModel<'a> {
    /// The table `element` of `page` is.
    pub fn of(page: &'a ParsedPage, element: ElementRef<'a>) -> Option<Self> {
        if is_html_named(element, "table") {
            Some(Self::html(page, element))
        } else if is_aria_table(element) {
            Some(Self::aria(page, element))
        } else {
            None
        }
    }

    /// Its rows, group after group.
    pub fn rows(&self) -> impl Iterator<Item = &Row<'a>> {
        self.groups.iter().flat_map(|group| &group.rows)
    }

    /// An HTML table's rows in their row groups, as the HTML Standard's table model groups them.
    fn html(page: &'a ParsedPage, table: ElementRef<'a>) -> Self {
        let mut groups: Vec<Group<'a>> = Vec::new();
        let mut loose = false;
        for child in shown_children(page, table) {
            match child.value().name() {
                name @ ("thead" | "tbody" | "tfoot") => {
                    loose = false;
                    let head = name == "thead";
                    let rows = shown_children(page, child)
                        .filter(|row| row.value().name() == "tr")
                        .map(|row| html_row(page, row, head))
                        .collect();
                    groups.push(Group {
                        element: Some(child),
                        rows,
                    });
                }
                "tr" => {
                    if !loose {
                        groups.push(Group {
                            element: None,
                            rows: Vec::new(),
                        });
                        loose = true;
                    }
                    if let Some(group) = groups.last_mut() {
                        group.rows.push(html_row(page, child, false));
                    }
                }
                _ => {}
            }
        }
        Self {
            page,
            element: table,
            kind: Kind::Html,
            groups,
        }
    }

    /// An ARIA table's rows (`role=row`), one group, each its cells by `aria-colspan` and
    /// `aria-rowspan`.
    fn aria(page: &'a ParsedPage, table: ElementRef<'a>) -> Self {
        let rows = parts_under(page, table, |role| role == ROW_ROLE)
            .into_iter()
            .map(|row| Row {
                head: false,
                cells: parts_under(page, row, |role| {
                    CELL_ROLES.iter().any(|(cell, _)| *cell == role)
                })
                .into_iter()
                .map(|cell| Cell {
                    element: cell,
                    columns: span(cell.attr("aria-colspan"), MOST_COLUMN_SPAN),
                    rows: span(cell.attr("aria-rowspan"), MOST_ROW_SPAN),
                    heads: aria_heads(cell),
                })
                .collect(),
            })
            .collect();
        Self {
            page,
            element: table,
            kind: Kind::Aria,
            groups: vec![Group {
                element: None,
                rows,
            }],
        }
    }
}

/// An HTML row and its cells (its `td` and `th` children), each by its spans and what it heads.
fn html_row<'a>(page: &'a ParsedPage, row: ElementRef<'a>, head: bool) -> Row<'a> {
    let cells: Vec<ElementRef<'_>> = shown_children(page, row)
        .filter(|cell| matches!(cell.value().name(), "td" | "th"))
        .collect();
    let holds_data = !head && cells.iter().any(|cell| cell.value().name() == "td");
    Row {
        head,
        cells: cells
            .into_iter()
            .map(|cell| Cell {
                element: cell,
                columns: span(cell.attr("colspan"), MOST_COLUMN_SPAN),
                rows: row_span(cell.attr("rowspan")),
                heads: html_heads(cell, head, holds_data),
            })
            .collect(),
    }
}

/// What an HTML cell heads, as the HTML Standard reads `th`.
fn html_heads(cell: ElementRef<'_>, head: bool, holds_data: bool) -> Option<Heads> {
    if cell.value().name() != "th" {
        return head.then_some(Heads::Column);
    }
    let scope = cell.attr("scope").unwrap_or("").trim().to_ascii_lowercase();
    match scope.as_str() {
        "col" | "colgroup" => Some(Heads::Column),
        "row" | "rowgroup" => Some(Heads::Row),
        _ if holds_data => Some(Heads::Row),
        _ => Some(Heads::Column),
    }
}

/// What an ARIA cell heads, by its role.
fn aria_heads(cell: ElementRef<'_>) -> Option<Heads> {
    let role = role_of(cell);
    CELL_ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .and_then(|(_, heads)| *heads)
}

/// The elements under `root` whose role `is_part` takes, in document order.
fn parts_under<'a>(
    page: &'a ParsedPage,
    root: ElementRef<'a>,
    is_part: impl Fn(&str) -> bool,
) -> Vec<ElementRef<'a>> {
    let mut found = Vec::new();
    let mut left: Vec<ElementRef<'a>> = shown_children(page, root).collect();
    left.reverse();
    while let Some(at) = left.pop() {
        if is_table(at) {
            continue;
        }
        if is_part(&role_of(at)) {
            found.push(at);
            continue;
        }
        let first = left.len();
        left.extend(shown_children(page, at));
        left[first..].reverse();
    }
    found
}

/// An element's ARIA role as the reading of tables reads it, whatever its case and spaces.
pub fn role_of(element: ElementRef<'_>) -> String {
    let written = element.attr("role").unwrap_or("").to_ascii_lowercase();
    let mut roles = written.split_ascii_whitespace();
    let first = roles.clone().next().unwrap_or("");
    roles
        .find(|role| KNOWN_ROLES.contains(role))
        .unwrap_or(first)
        .to_string()
}

/// Whether an element is a table ARIA makes.
fn is_aria_table(element: ElementRef<'_>) -> bool {
    !is_html_named(element, "table") && TABLE_ROLES.contains(&role_of(element).as_str())
}

/// Whether an element is a table, an HTML one or one ARIA makes.
fn is_table(element: ElementRef<'_>) -> bool {
    is_html_named(element, "table") || is_aria_table(element)
}

/// A span attribute as the HTML Standard reads `colspan` and `rowspan`.
fn span(written: Option<&str>, most: usize) -> usize {
    let digits = leading_digits(written);
    if digits.is_empty() {
        return 1;
    }
    match digits.parse::<usize>() {
        Ok(0) => 1,
        Ok(value) => value.min(most),
        // More digits than a number holds: past the most anyway.
        Err(_) => most,
    }
}

/// A cell's `rowspan` as the HTML Standard reads it ([`span`]), `0` to the end of its row group
/// ([`MOST_ROW_SPAN`], which the grid cuts there).
fn row_span(written: Option<&str>) -> usize {
    let digits = leading_digits(written);
    if !digits.is_empty() && digits.bytes().all(|digit| digit == b'0') {
        return MOST_ROW_SPAN;
    }
    span(written, MOST_ROW_SPAN)
}

/// The digits an attribute starts with, past ASCII white space.
fn leading_digits(written: Option<&str>) -> &str {
    let trimmed = written
        .unwrap_or("")
        .trim_start_matches(|c: char| c.is_ascii_whitespace());
    let end = trimmed
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(trimmed.len());
    &trimmed[..end]
}
