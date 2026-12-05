//! Whether an HTML table holds data or lays out the page.

use html_markdown::ParsedPage;
use scraper::ElementRef;

use super::{TableModel, role_of};
use crate::dom::elements::is_html_named;
use crate::dom::shown::shown_children;

/// The roles by which an author says a table lays the page out.
const PRESENTATION_ROLES: &[&str] = &["presentation", "none"];

/// Whether the HTML table `table` lays the page out rather than holding data.
pub fn lays_out(table: &TableModel<'_>) -> bool {
    if PRESENTATION_ROLES.contains(&role_of(table.element).as_str()) {
        return true;
    }
    if has_header(table) {
        return false;
    }
    table.rows().any(|row| {
        row.cells
            .iter()
            .any(|cell| holds_table(table.page, cell.element))
    }) || table.rows().count() <= 1
}

/// Whether a table has a header: a caption, a `thead`, or a header cell of its own.
pub fn has_header(table: &TableModel<'_>) -> bool {
    shown_children(table.page, table.element)
        .any(|child| is_html_named(child, "caption") || is_html_named(child, "thead"))
        || table.rows().any(|row| {
            row.cells
                .iter()
                .any(|cell| is_html_named(cell.element, "th"))
        })
}

/// Whether an element of `page` holds a table anywhere under it.
fn holds_table(page: &ParsedPage, element: ElementRef<'_>) -> bool {
    let mut left: Vec<ElementRef<'_>> = shown_children(page, element).collect();
    while let Some(at) = left.pop() {
        if is_html_named(at, "table") {
            return true;
        }
        left.extend(shown_children(page, at));
    }
    false
}

#[cfg(test)]
#[path = "../../tests/unit/tables/rule.rs"]
mod tests;
