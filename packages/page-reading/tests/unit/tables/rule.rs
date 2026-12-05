use super::*;
use crate::sample::parse;

/// Whether each table of `body`, in page order, lays the page out.
fn laid_out(body: &str) -> Vec<bool> {
    let page = parse(&format!("<html><body>{body}</body></html>"));
    page.html()
        .root_element()
        .descendent_elements()
        .filter_map(|element| TableModel::of(&page, element))
        .map(|table| lays_out(&table))
        .collect()
}

#[test]
fn the_author_says_a_table_lays_out() {
    assert_eq!(
        laid_out(
            "<table role='Presentation'><caption>c</caption><tr><th>a</th><th>b</th></tr>\
             <tr><td>1</td><td>2</td></tr></table>"
        ),
        [true]
    );
}

#[test]
fn a_table_with_a_header_holds_data() {
    // A navigation box: a heading cell for each group, a table in a cell.
    assert_eq!(
        laid_out(
            "<table><tr><th colspan='2'>Group</th></tr>\
             <tr><th>Sub</th><td><table><tr><td>a</td><td>b</td></tr></table></td></tr></table>"
        ),
        [false, true]
    );
    // A header and one data row; a caption alone.
    assert_eq!(
        laid_out(
            "<table><thead><tr><th>A</th><th>B</th></tr></thead><tr><td>1</td><td>2</td></tr></table>\
             <table><caption>Totals</caption><tr><td>all</td></tr></table>"
        ),
        [false, false]
    );
}

#[test]
fn without_a_header_a_table_in_a_cell_or_one_row_lays_out() {
    assert_eq!(
        laid_out(
            "<table><tr><td><div><table><tr><td>a</td></tr><tr><td>b</td></tr></table></div></td></tr>\
             <tr><td>c</td></tr></table>"
        ),
        [true, false]
    );
    assert_eq!(
        laid_out(
            "<table><tr><td>a</td><td>b</td></tr><tr hidden><td>c</td><td>d</td></tr></table>"
        ),
        [true]
    );
}

#[test]
fn rows_of_any_shape_hold_data() {
    // Spans, a cell of blocks, rows of different widths.
    assert_eq!(
        laid_out(
            "<table><tr><td rowspan='3'>a</td><td>1</td></tr><tr><td>2</td></tr>\
             <tr><td><ul><li>x</li></ul><p>y</p><p>z</p></td><td>3</td><td>4</td></tr></table>"
        ),
        [false]
    );
}
