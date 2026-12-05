//! `tables`: every data table the page shows (HTML and ARIA), with caption, preceding heading,
//! header rows and columns, and rows on the grid with spans resolved.

mod headers;
mod shape;

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use html_markdown::address::address_in;
use html_markdown::{Element, ElementId, LeaveOut, ParsedPage, Reason};
use scraper::ElementRef;
use url::Url;

pub(crate) use self::shape::TablesPart;
use self::shape::{Cell, Kind, Link, Place, Slot, Table};
use crate::LeavingOut;
use crate::parsers::tables::helpers::text::{line_of, lines};
use page_reading::{
    Dom, Grid, PathSets, TableModel, collapsed, elements, find_runs, has_header, is_html_named,
    join, lays_out, role_of, shown_children, shows,
};

/// Headings, by their tags.
const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

/// A data table found on the page, and the heading before it.
struct Found<'a> {
    model: TableModel<'a>,
    heading: Option<String>,
}

/// The parents of the page's lists whose items are several table rows each, found the first time
/// they are asked for.
struct RowLists<'h> {
    page: &'h ParsedPage,
    parents: OnceCell<HashSet<ElementId>>,
}

impl RowLists<'_> {
    /// Whether `element` is the parent of such a list.
    fn hold(&self, element: ElementRef<'_>) -> bool {
        self.parents
            .get_or_init(|| row_list_parents(self.page))
            .contains(&key(element))
    }
}

/// The data tables of `page`, of which the page side leaves out `leaving`.
pub(crate) fn of_page(page: &ParsedPage, leaving: &LeavingOut) -> TablesPart {
    let Some(body) = page
        .html()
        .root_element()
        .child_elements()
        .find(|child| is_html_named(*child, "body"))
    else {
        return TablesPart::default();
    };
    let base = page.base();
    let row_lists = RowLists {
        page,
        parents: OnceCell::new(),
    };
    let found = found(page, body, leaving, &row_lists);
    let places: HashMap<ElementId, usize> = found
        .iter()
        .enumerate()
        .map(|(at, found)| (key(found.model.element), at))
        .collect();
    let mut tables: Vec<Table> = found
        .iter()
        .map(|found| table_of(page, found, body, base, &places))
        .collect();
    place_nested(&mut tables);
    TablesPart { tables }
}

/// The data tables under `body`, in page order, each with the heading before it.
fn found<'a>(
    page: &'a ParsedPage,
    body: ElementRef<'a>,
    leaving: &LeavingOut,
    row_lists: &RowLists<'_>,
) -> Vec<Found<'a>> {
    let selectors = leaving.selectors();
    let mut caller = leaving.caller(page);
    let mut read_into = |element: ElementRef<'_>| {
        if !shows(page, element) {
            return false;
        }
        let element = Element::from(element);
        !matches!(
            caller.leave_out(element),
            Some(Reason::Notice | Reason::DrawnOtherwise)
        ) && !element.matches_any(&selectors)
    };
    let mut tables = Vec::new();
    let mut heading: Option<String> = None;
    let mut left = Vec::new();
    if read_into(body) {
        left.push(body);
    }
    while let Some(at) = left.pop() {
        if HEADINGS.contains(&at.value().name()) || role_of(at) == "heading" {
            let line = line_of(page, at);
            if !line.is_empty() {
                heading = Some(line);
            }
        }
        if let Some(model) = TableModel::of(page, at)
            && holds_data(&model, row_lists)
        {
            tables.push(Found {
                model,
                heading: heading.clone(),
            });
        }
        let first = left.len();
        left.extend(
            at.children()
                .filter_map(ElementRef::wrap)
                .filter(|child| read_into(*child)),
        );
        left[first..].reverse();
    }
    tables
}

/// Whether a table holds data.
fn holds_data(table: &TableModel<'_>, row_lists: &RowLists<'_>) -> bool {
    match table.kind {
        page_reading::Kind::Html => {
            !lays_out(table)
                && (has_header(table)
                    || !std::iter::once(table.element)
                        .chain(
                            table
                                .groups
                                .iter()
                                .filter_map(|group| group.element)
                                .filter(|group| is_html_named(*group, "tbody")),
                        )
                        .any(|parent| row_lists.hold(parent)))
        }
        page_reading::Kind::Aria => true,
    }
}

/// The parents of the page's lists whose items are several siblings each, the first of them a row.
fn row_list_parents(page: &ParsedPage) -> HashSet<ElementId> {
    let dom = Dom::build(page);
    let paths = PathSets::compute(&dom);
    let runs = find_runs(&dom, &paths);
    join(&dom, &paths, runs)
        .iter()
        .filter(|list| {
            list.items
                .first()
                .is_some_and(|item| item.len() > 1 && is_html_named(dom.node(item[0]).el, "tr"))
        })
        .flat_map(|list| &list.parents)
        .map(|&parent| key(dom.node(parent).el))
        .collect()
}

/// A found table read whole, its nested data tables by their places in `places`.
fn table_of(
    page: &ParsedPage,
    found: &Found<'_>,
    body: ElementRef<'_>,
    base: &Url,
    places: &HashMap<ElementId, usize>,
) -> Table {
    let grid = Grid::of(&found.model);
    let (header_rows, header_columns) = headers::counts(&grid);
    let rows = grid
        .rows
        .iter()
        .map(|slots| {
            slots
                .iter()
                .map(|slot| match *slot {
                    page_reading::Slot::Cell(cell) => Some(Slot::Cell(cell_of(
                        page,
                        cell.element,
                        cell.heads.is_some(),
                        base,
                        places,
                    ))),
                    page_reading::Slot::Spanned { row, column } => Some(Slot::Spanned {
                        spanned_from: [row, column],
                    }),
                    page_reading::Slot::Empty => None,
                })
                .collect()
        })
        .collect();
    Table {
        kind: match found.model.kind {
            page_reading::Kind::Html => Kind::Html,
            page_reading::Kind::Aria => Kind::Aria,
        },
        caption: caption_of(page, found.model.element, body),
        heading: found.heading.clone(),
        columns: grid.columns,
        header_rows,
        header_columns,
        inside: None,
        rows,
    }
}

/// What a cell holds: its lines of text, its links, the found data tables inside it (by their
/// places), each standing as a line end in its text.
fn cell_of(
    page: &ParsedPage,
    cell: ElementRef<'_>,
    header: bool,
    base: &Url,
    places: &HashMap<ElementId, usize>,
) -> Cell {
    let mut tables = Vec::new();
    let text = lines(page, cell, &mut |element| match places.get(&key(element)) {
        Some(&at) => {
            tables.push(at);
            true
        }
        None => false,
    });
    Cell {
        text,
        header,
        links: links_of(page, cell, base, places),
        tables,
    }
}

/// The links under a cell, each its text on one line and its address.
fn links_of(
    page: &ParsedPage,
    cell: ElementRef<'_>,
    base: &Url,
    places: &HashMap<ElementId, usize>,
) -> Vec<Link> {
    let mut links = Vec::new();
    let mut left: Vec<ElementRef<'_>> = shown_children(page, cell).collect();
    left.reverse();
    while let Some(at) = left.pop() {
        if places.contains_key(&key(at)) {
            continue;
        }
        if is_html_named(at, "a")
            && let Some(url) = address_in(at.value(), "href", base)
        {
            links.push(Link {
                text: line_of(page, at),
                url: url.into(),
            });
            continue;
        }
        let first = left.len();
        left.extend(shown_children(page, at));
        left[first..].reverse();
    }
    links
}

/// A table's own caption: its `caption`, else its `aria-label`, else the text of what its
/// `aria-labelledby` names.
fn caption_of(page: &ParsedPage, table: ElementRef<'_>, body: ElementRef<'_>) -> Option<String> {
    let caption = table
        .child_elements()
        .find(|child| is_html_named(*child, "caption"))
        .map_or_default(|caption| line_of(page, caption));
    if !caption.is_empty() {
        return Some(caption);
    }
    let label = collapsed([table.attr("aria-label").unwrap_or("")]);
    if !label.is_empty() {
        return Some(label);
    }
    let named: Vec<String> = table
        .attr("aria-labelledby")
        .unwrap_or("")
        .split_ascii_whitespace()
        .filter_map(|id| elements(body).find(|element| element.attr("id") == Some(id)))
        .map(|labelled| line_of(page, labelled))
        .collect();
    let text = collapsed([named.join(" ").as_str()]);
    (!text.is_empty()).then_some(text)
}

/// Each table's place in the tables of the page, the nested ones after the one they are in.
fn place_nested(tables: &mut [Table]) {
    for at in 0..tables.len() {
        let mut nested = Vec::new();
        for (row, slots) in tables[at].rows.iter().enumerate() {
            for (column, slot) in slots.iter().enumerate() {
                if let Some(Slot::Cell(cell)) = slot {
                    nested.extend(cell.tables.iter().map(|&inner| (inner, row, column)));
                }
            }
        }
        for (inner, row, column) in nested {
            if let Some(table) = tables.get_mut(inner)
                && table.inside.is_none()
            {
                table.inside = Some(Place {
                    table: at,
                    row,
                    column,
                });
            }
        }
    }
}

/// What tells an element from every other of its page.
fn key(element: ElementRef<'_>) -> ElementId {
    Element::from(element).id()
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/tables/outputs/tables/mod.rs"]
mod tests;
