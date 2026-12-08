use doc_markdown::ParsedPage;
use scraper::ElementRef;

use super::*;
use crate::parsers::records::sample::seed;

fn named<'a>(page: &'a ParsedPage, tag: &str) -> Vec<ElementRef<'a>> {
    page.html()
        .root_element()
        .descendent_elements()
        .filter(|element| element.value().name() == tag)
        .collect()
}

#[test]
fn detects_layout_markers() {
    let html = crate::parsers::records::sample::parse(
        "<body><table><tr><td><table><tr><td>x</td></tr></table></td></tr></table>\
             <table><tr><td colspan='3'><div><p>a</p><p>b</p></div></td><td><div>ok</div></td></tr></table></body>",
    );
    let tables = named(&html, "table");
    assert!(holds_table(&html, tables[0]));
    assert!(!holds_table(&html, tables[2]));
    let seed = seed().tables;
    let cells = named(&html, "td");
    assert!(has_block_layout(&html, cells[0], &seed));
    assert!(has_block_layout(&html, cells[2], &seed));
    assert!(!has_block_layout(&html, cells[3], &seed));
}

#[test]
fn reads_only_lists_of_records() {
    // Data tables by the parsers' rule, each no list.
    let html = crate::parsers::records::sample::parse(
        "<body>\
         <table><thead><tr><th>A</th><th>B</th></tr></thead><tr><td>1</td><td>2</td></tr></table>\
         <table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td><table><tr><td>x</td></tr></table></td></tr>\
           <tr><td>3</td><td>4</td></tr></table>\
         <table><tr><th>A</th><th>B</th></tr><tr><td rowspan='3'>a</td><td>1</td></tr>\
           <tr><td>2</td></tr><tr><td>3</td></tr></table>\
         <table><tr><th>Name</th><th>Price</th></tr><tr><td>Apple</td><td>1</td></tr>\
           <tr><td>Pear</td><td>2</td></tr></table>\
         </body>",
    );
    let read: Vec<Option<List>> = named(&html, "table")
        .into_iter()
        .filter(|table| {
            table
                .parent()
                .and_then(ElementRef::wrap)
                .is_some_and(|parent| parent.value().name() == "body")
        })
        .filter_map(|table| TableModel::of(&html, table))
        .map(|table| list_of(&table, &seed().tables))
        .collect();
    assert_eq!(read.len(), 4);
    assert!(read[..3].iter().all(Option::is_none));
    let list = read[3].as_ref().expect("a list of records");
    assert_eq!(
        (list.header, list.body.as_slice(), list.width),
        (Some(0), &[1, 2][..], 2)
    );
}
