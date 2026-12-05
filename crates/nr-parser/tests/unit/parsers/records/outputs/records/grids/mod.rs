use super::*;
use crate::parsers::records::outputs::records::sample::parse;

fn table(html: &str) -> Option<Table> {
    let html = parse(&format!("<body>{html}</body>"));
    let dom = Dom::build(&html);
    read_table(&dom, 1)
}

#[test]
fn reads_header_and_colspan() {
    let t = table(
        "<table><thead><tr><th>Name</th><th colspan='2'>Price</th></tr></thead>\
             <tbody><tr><td>a</td><td>1</td><td>EUR</td></tr><tr><td>b</td><td colspan='2'>n/a</td></tr></tbody></table>",
    )
    .unwrap();
    assert_eq!(
        t.header.as_deref(),
        Some(&["Name".to_string(), "Price".into(), "Price".into()][..])
    );
    assert_eq!(t.rows.len(), 2);
    assert!(t.rows[1][2].is_none());
}

#[test]
fn first_row_of_th_is_the_header() {
    let t = table("<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr><tr><td>3</td><td>4</td></tr></table>").unwrap();
    assert_eq!(t.header.unwrap(), ["A", "B"]);
    assert_eq!(t.rows.len(), 2);
}

#[test]
fn rejects_layout_tables() {
    // Single column.
    assert!(table("<table><tr><td>a</td></tr><tr><td>b</td></tr></table>").is_none());
    // One data row.
    assert!(
        table("<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>")
            .is_none()
    );
    // Records over alternating rows, no header (news-list style).
    let rows = "<tr class='athing'><td class='rank'>1.</td><td class='title'><a href='/x'>Story</a></td></tr>\
                    <tr><td colspan='1'></td><td class='subtext'>10 points</td></tr>";
    assert!(table(&format!("<table>{}</table>", rows.repeat(3))).is_none());
    // Cells holding layout.
    let cell = "<td><div><p>x</p></div><div>y</div></td>";
    assert!(
        table(&format!(
            "<table>{}</table>",
            format!("<tr>{cell}{cell}</tr>").repeat(3)
        ))
        .is_none()
    );
}
