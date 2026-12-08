//! The `tables` parser: every data table a page shows (HTML and ARIA), with caption, preceding
//! heading, header rows and columns, and rows on the grid with spans resolved.

mod headers;
mod shape;

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use doc_markdown::address::address_in;
use doc_markdown::{Element, ElementId, LeaveOut, ParsedPage};
use nr_shared::model::FormatSpec;
use scraper::ElementRef;
use url::Url;

use self::shape::{Cell, Kind, Link, Place, Slot, Table, TablesPart};
use crate::parsers::page::{PAGE, page_json, page_of};
use crate::{Document, DocumentPage, Makes, OnePage, Outputs, ParseError, Parser};
use page_reading::{
    Dom, Grid, PathSets, TableModel, Take, bounded_text, collapsed, elements, find_runs,
    has_header, is_heading, is_html_named, join, lays_out, shown_children, shown_lines, shows,
};

/// JSON: every data table the page shows, as rows of cells on its grid.
pub(crate) const TABLES: FormatSpec = FormatSpec::new("tables", "json", "application/json", true);

const MAKES: &[Makes] = &[Makes {
    format: TABLES,
    of: PAGE,
}];

pub(crate) struct TablesParser;

#[async_trait]
impl Parser for TablesParser {
    fn makes(&self) -> &'static [Makes] {
        MAKES
    }

    async fn convert(
        &self,
        doc: Document,
        page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let page = page_of(page)?;
        let pages = doc.pages;
        page_json("tables", &TABLES, &page, out, move |page| {
            let parsed = page.parsed()?;
            let leaving = pages.leaving_out(parsed.url());
            let dom = || page.dom();
            Ok(of_page(parsed, &mut leaving.page(parsed), &dom)?.to_json())
        })
        .await
    }
}

/// A data table found on the page, and the heading before it.
struct Found<'a> {
    model: TableModel<'a>,
    heading: Option<String>,
}

/// The page's body indexed and the tag paths of its elements, made the first time they are asked
/// for, once a page.
type DomOf<'d, 'p> = dyn Fn() -> Result<(&'p Dom<'p>, &'p PathSets), ParseError> + 'd;

/// The parents of the page's lists whose items are several table rows each, found the first time
/// they are asked for.
struct RowLists<'d, 'p> {
    dom: &'d DomOf<'d, 'p>,
    parents: OnceCell<HashSet<ElementId>>,
}

impl RowLists<'_, '_> {
    /// Whether `element` is the parent of such a list.
    fn hold(&self, element: ElementRef<'_>) -> Result<bool, ParseError> {
        if let Some(parents) = self.parents.get() {
            return Ok(parents.contains(&key(element)));
        }
        let (dom, paths) = (self.dom)()?;
        let parents = self.parents.get_or_init(|| row_list_parents(dom, paths));
        Ok(parents.contains(&key(element)))
    }
}

/// The data tables of `page`, of which its page side `one` leaves out the notices; `dom` gives the
/// page indexed, to tell its lists of rows.
///
/// # Errors
/// [`ParseError::Canceled`] once the page's stop is told, while the page is indexed.
fn of_page<'p>(
    page: &'p ParsedPage,
    one: &mut OnePage<'_>,
    dom: &DomOf<'_, 'p>,
) -> Result<TablesPart, ParseError> {
    let Some(body) = page
        .html()
        .root_element()
        .child_elements()
        .find(|child| is_html_named(*child, "body"))
    else {
        return Ok(TablesPart::default());
    };
    let base = page.base();
    let row_lists = RowLists {
        dom,
        parents: OnceCell::new(),
    };
    let found = found(page, body, one, &row_lists)?;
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
    Ok(TablesPart { tables })
}

/// The data tables under `body`, in page order, each with the heading before it.
fn found<'a>(
    page: &'a ParsedPage,
    body: ElementRef<'a>,
    one: &mut OnePage<'_>,
    row_lists: &RowLists<'_, '_>,
) -> Result<Vec<Found<'a>>, ParseError> {
    let mut notices = one.notices();
    let mut read_into = |element: ElementRef<'_>| {
        shows(page, element) && notices.leave_out(Element::from(element)).is_none()
    };
    let mut tables = Vec::new();
    let mut heading: Option<String> = None;
    let mut left = Vec::new();
    if read_into(body) {
        left.push(body);
    }
    while let Some(at) = left.pop() {
        if is_heading(at) {
            let line = line_of(page, at);
            if !line.is_empty() {
                heading = Some(line);
            }
        }
        if let Some(model) = TableModel::of(page, at)
            && holds_data(&model, row_lists)?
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
    Ok(tables)
}

/// Whether a table holds data.
fn holds_data(table: &TableModel<'_>, row_lists: &RowLists<'_, '_>) -> Result<bool, ParseError> {
    match table.kind {
        page_reading::Kind::Html => {
            if lays_out(table) {
                return Ok(false);
            }
            if has_header(table) {
                return Ok(true);
            }
            let parents = std::iter::once(table.element).chain(
                table
                    .groups
                    .iter()
                    .filter_map(|group| group.element)
                    .filter(|group| is_html_named(*group, "tbody")),
            );
            for parent in parents {
                if row_lists.hold(parent)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        page_reading::Kind::Aria => Ok(true),
    }
}

/// The parents of the page's lists whose items are several siblings each, the first of them a row.
fn row_list_parents(dom: &Dom<'_>, paths: &PathSets) -> HashSet<ElementId> {
    let runs = find_runs(dom, paths);
    join(dom, paths, runs)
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
    base: Option<&Url>,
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
    base: Option<&Url>,
    places: &HashMap<ElementId, usize>,
) -> Cell {
    let mut tables = Vec::new();
    let text = shown_lines(page, cell, &mut |element| match places.get(&key(element)) {
        Some(&at) => {
            tables.push(at);
            Take::LineEnd
        }
        None => Take::Text,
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
    base: Option<&Url>,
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

/// The text `root`, an element of `page`, shows, on one line.
fn line_of(page: &ParsedPage, root: ElementRef<'_>) -> String {
    bounded_text(page, root, usize::MAX)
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
#[path = "../../../tests/unit/parsers/tables/mod.rs"]
mod tests;
