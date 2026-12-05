use super::*;
use crate::sample::parse;
use crate::tables::TableModel;

/// Each slot of the grid of the first table of `html`.
fn slots(html: &str) -> (Vec<Vec<String>>, usize) {
    let page = parse(html);
    let table = page
        .html()
        .root_element()
        .descendent_elements()
        .find(|element| element.value().name() == "table")
        .unwrap();
    let model = TableModel::of(&page, table).unwrap();
    let grid = Grid::of(&model);
    let rows = grid
        .rows
        .iter()
        .map(|slots| {
            slots
                .iter()
                .map(|slot| match slot {
                    Slot::Cell(cell) => cell.element.text().collect(),
                    Slot::Spanned { row, column } => format!("^{row},{column}"),
                    Slot::Empty => "-".to_string(),
                })
                .collect()
        })
        .collect();
    (rows, grid.columns)
}

#[test]
fn cells_are_placed_as_the_table_model_places_them() {
    let (rows, columns) = slots(
        "<table>\
           <thead><tr><th rowspan=2>Name</th><th colspan=2>Price</th></tr>\
                  <tr><th>Net</th><th>Gross</th></tr></thead>\
           <tbody><tr><td rowspan=0>a</td><td>1</td><td>2</td></tr>\
                  <tr><td hidden>h</td><td>3</td><td>4</td></tr></tbody>\
           <tbody><tr><td>b</td><td colspan=1000>5</td></tr><tr><td>c</td></tr></tbody>\
         </table>",
    );
    // A row span ends with its group, a hidden cell takes no slot, and a span past the cells
    // present widens nothing.
    assert_eq!(
        rows,
        [
            ["Name", "Price", "^0,1"],
            ["^0,0", "Net", "Gross"],
            ["a", "1", "2"],
            ["^2,0", "3", "4"],
            ["b", "5", "^4,1"],
            ["c", "-", "-"],
        ]
    );
    assert_eq!(columns, 3);
}
