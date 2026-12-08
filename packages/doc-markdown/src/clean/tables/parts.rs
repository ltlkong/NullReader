//! What a table is by its markup.

use ego_tree::NodeRef;
use scraper::Node;
use scraper::node::Element;

use super::grid::{Placed, grid_of};
use super::read::{Cell, Heads, Read, blank_cell};
use super::view::{child_elements, drawn};
use crate::read::Reading;
use crate::read::elements::html_tag;

/// The ARIA roles of a table.
const TABLE_ROLES: [&str; 3] = ["table", "grid", "treegrid"];

/// The ARIA roles that say an element only lays out what it holds.
const PRESENTATION_ROLES: [&str; 2] = ["presentation", "none"];

/// The parts of a table below it, by the ARIA roles that make an element one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    RowGroup,
    Row,
    HeaderCell,
    DataCell,
}

fn part_of(role: &str) -> Option<Part> {
    match role {
        "rowgroup" => Some(Part::RowGroup),
        "row" => Some(Part::Row),
        "columnheader" | "rowheader" => Some(Part::HeaderCell),
        "cell" | "gridcell" => Some(Part::DataCell),
        _ => None,
    }
}

/// The most columns a cell spans (the HTML Standard clamps `colspan` there).
const MOST_COLUMN_SPAN: usize = 1000;

/// The most rows a cell spans (the HTML Standard clamps `rowspan` there).
const MOST_ROW_SPAN: usize = 65_534;

/// An element's ARIA role as the readers of tables read it, whatever its case and spaces.
fn role_in(element: &Element) -> String {
    let written = element.attr("role").unwrap_or("").to_ascii_lowercase();
    let mut roles = written.split_ascii_whitespace();
    let first = roles.clone().next().unwrap_or("");
    roles
        .find(|role| {
            TABLE_ROLES.contains(role)
                || PRESENTATION_ROLES.contains(role)
                || part_of(role).is_some()
        })
        .unwrap_or(first)
        .to_owned()
}

/// Whether an element is a table: a `table`, or one whose role is a table's.
pub(in crate::clean) fn is_table(element: &Element) -> bool {
    html_tag(element) == "table" || TABLE_ROLES.contains(&role_in(element).as_str())
}

/// Whether an element is an ARIA table: its role is a table's, and it is no HTML `table` (read as
/// one).
fn is_aria_table(element: &Element) -> bool {
    html_tag(element) != "table" && TABLE_ROLES.contains(&role_in(element).as_str())
}

/// An HTML table's rows in their row groups, in page order.
fn row_groups<'a>(table: NodeRef<'a, Node>) -> Vec<Vec<NodeRef<'a, Node>>> {
    let mut groups: Vec<Vec<NodeRef<'a, Node>>> = Vec::new();
    let mut loose = false;
    for (child, element) in child_elements(table) {
        match html_tag(element) {
            "thead" | "tbody" | "tfoot" => {
                loose = false;
                groups.push(
                    child_elements(child)
                        .filter(|(_, row)| html_tag(row) == "tr")
                        .map(|(row, _)| row)
                        .collect(),
                );
            }
            "tr" => {
                if !loose {
                    groups.push(Vec::new());
                    loose = true;
                }
                groups.last_mut().expect("a group").push(child);
            }
            _ => {}
        }
    }
    groups
}

/// A row's cells: its `td` and `th` children.
fn cells_of(row: NodeRef<'_, Node>) -> impl Iterator<Item = (NodeRef<'_, Node>, &Element)> {
    child_elements(row).filter(|(_, cell)| matches!(html_tag(cell), "td" | "th"))
}

/// Whether an HTML table has a header: a caption, a `thead`, or a header cell of its own.
fn has_header(table: NodeRef<'_, Node>) -> bool {
    child_elements(table).any(|(_, child)| matches!(html_tag(child), "caption" | "thead"))
        || row_groups(table)
            .iter()
            .flatten()
            .any(|&row| cells_of(row).any(|(_, cell)| html_tag(cell) == "th"))
}

/// Whether an element holds an HTML table anywhere under it.
fn holds_table(node: NodeRef<'_, Node>) -> bool {
    node.descendants().skip(1).any(|inner| {
        inner
            .value()
            .as_element()
            .is_some_and(|element| html_tag(element) == "table")
    })
}

/// Whether an HTML table lays the page out rather than holding data.
pub(super) fn is_layout(table: NodeRef<'_, Node>, element: &Element) -> bool {
    if PRESENTATION_ROLES.contains(&role_in(element).as_str()) {
        return true;
    }
    if has_header(table) {
        return false;
    }
    let groups = row_groups(table);
    let rows = groups.iter().flatten();
    if rows
        .clone()
        .any(|&row| cells_of(row).any(|(cell, _)| holds_table(cell)))
    {
        return true;
    }
    rows.count() <= 1
}

/// A span attribute as the HTML Standard reads `colspan` and `rowspan`.
fn span_of(written: Option<&str>, most: usize) -> usize {
    let written = written
        .unwrap_or("")
        .trim_start_matches(|c: char| c.is_whitespace());
    let digits = &written[..written
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(written.len())];
    match digits.trim_start_matches('0') {
        "" => 1,
        value => value.parse::<usize>().map_or(most, |value| value.min(most)),
    }
}

pub(super) fn column_span_of(element: &Element) -> usize {
    span_of(element.attr("colspan"), MOST_COLUMN_SPAN)
}

/// A cell's `rowspan`: `0` spans to the end of its row group (the grid cuts it there).
fn row_span_of(element: &Element) -> usize {
    let written = element.attr("rowspan").unwrap_or("").trim_start();
    let zeros = written.bytes().take_while(|&b| b == b'0').count();
    if zeros > 0 && !written[zeros..].starts_with(|c: char| c.is_ascii_digit()) {
        return MOST_ROW_SPAN;
    }
    span_of(Some(written), MOST_ROW_SPAN)
}

/// What an HTML cell heads, as the HTML Standard reads `th`.
fn html_heads(cell: &Element, in_head: bool, row_holds_data: bool) -> Heads {
    if html_tag(cell) != "th" {
        return if in_head {
            Heads::Column
        } else {
            Heads::Nothing
        };
    }
    match cell
        .attr("scope")
        .map(|scope| scope.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("col" | "colgroup") => Heads::Column,
        Some("row" | "rowgroup") => Heads::Row,
        _ if row_holds_data => Heads::Row,
        _ => Heads::Column,
    }
}

/// A table read on its grid: an HTML `table` by its row groups, rows and cells, any other element
/// by its parts' roles.
pub(super) fn read<'a>(table: NodeRef<'a, Node>, reading: &Reading<'_>) -> Read<'a> {
    let element = table.value().as_element().expect("an element");
    let groups = if is_aria_table(element) {
        vec![aria_rows(table, reading)]
    } else {
        html_rows(table, reading)
    };
    Read::of(grid_of(groups))
}

/// An HTML table's rows in their row groups, each its drawn cells.
fn html_rows<'a>(
    table: NodeRef<'a, Node>,
    reading: &Reading<'_>,
) -> Vec<Vec<Vec<Placed<Cell<'a>>>>> {
    row_groups(table)
        .into_iter()
        .map(|rows| {
            rows.into_iter()
                .filter(|&row| drawn(reading, row))
                .map(|row| {
                    let in_head = row
                        .parent()
                        .and_then(|group| group.value().as_element())
                        .is_some_and(|group| html_tag(group) == "thead");
                    let cells: Vec<_> = cells_of(row)
                        .filter(|&(cell, _)| drawn(reading, cell))
                        .collect();
                    let holds_data = !in_head
                        && cells
                            .iter()
                            .skip_while(|(node, cell)| html_tag(cell) == "td" && blank_cell(*node))
                            .any(|(_, cell)| html_tag(cell) == "td");
                    cells
                        .into_iter()
                        .map(|(cell, element)| Placed {
                            value: Cell {
                                elements: vec![cell],
                                heads: html_heads(element, in_head, holds_data),
                            },
                            columns: column_span_of(element),
                            rows: row_span_of(element),
                        })
                        .collect()
                })
                .collect()
        })
        .collect()
}

/// The elements under `root` that are a part of `wanted`, not entering a table of its own nor a
/// part found.
fn aria_parts_under<'a>(root: NodeRef<'a, Node>, wanted: &[Part]) -> Vec<NodeRef<'a, Node>> {
    let mut found = Vec::new();
    let mut left: Vec<NodeRef<'a, Node>> = child_elements(root).map(|(child, _)| child).collect();
    left.reverse();
    while let Some(node) = left.pop() {
        let element = node.value().as_element().expect("an element");
        if is_table(element) {
            continue;
        }
        if part_of(&role_in(element)).is_some_and(|part| wanted.contains(&part)) {
            found.push(node);
            continue;
        }
        let at = left.len();
        left.extend(child_elements(node).map(|(child, _)| child));
        left[at..].reverse();
    }
    found
}

/// An ARIA table's rows, one group, each its drawn cells by `aria-colspan` and `aria-rowspan`, what
/// each heads by its role.
fn aria_rows<'a>(table: NodeRef<'a, Node>, reading: &Reading<'_>) -> Vec<Vec<Placed<Cell<'a>>>> {
    aria_parts_under(table, &[Part::Row])
        .into_iter()
        .filter(|&row| drawn(reading, row))
        .map(|row| {
            aria_parts_under(row, &[Part::HeaderCell, Part::DataCell])
                .into_iter()
                .filter(|&cell| drawn(reading, cell))
                .map(|cell| {
                    let element = cell.value().as_element().expect("an element");
                    let heads = match role_in(element).as_str() {
                        "columnheader" => Heads::Column,
                        "rowheader" => Heads::Row,
                        _ => Heads::Nothing,
                    };
                    Placed {
                        value: Cell {
                            elements: vec![cell],
                            heads,
                        },
                        columns: span_of(element.attr("aria-colspan"), MOST_COLUMN_SPAN),
                        rows: span_of(element.attr("aria-rowspan"), MOST_ROW_SPAN),
                    }
                })
                .collect()
        })
        .collect()
}

/// A table's captions the page draws: its `caption` children.
pub(super) fn captions<'a>(
    table: NodeRef<'a, Node>,
    reading: &Reading<'_>,
) -> Vec<NodeRef<'a, Node>> {
    child_elements(table)
        .filter(|&(child, element)| html_tag(element) == "caption" && drawn(reading, child))
        .map(|(child, _)| child)
        .collect()
}
