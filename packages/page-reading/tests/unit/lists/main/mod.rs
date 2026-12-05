use super::*;
use crate::sample::parse;

#[test]
fn the_main_list_is_the_heaviest_outside_the_chrome() {
    let item = |n: usize| {
        format!(
            "<article><h2><a href=\"/s/{n}\">A story with a long enough title {n}</a></h2>\
             <p>Some words about story {n}, more than a few of them.</p><span>{n} points</span></article>"
        )
    };
    let html = parse(&format!(
        "<body><nav><ul><li><a href=\"/a\">Alpha</a></li><li><a href=\"/b\">Beta</a></li>\
         <li><a href=\"/c\">Gamma</a></li><li><a href=\"/d\">Delta</a></li></ul></nav>\
         <main><div class=\"feed\">{}</div></main>\
         <aside><ul><li><a href=\"/x\">x</a></li><li><a href=\"/y\">y</a></li><li><a href=\"/z\">z</a></li></ul></aside></body>",
        (1..=6).map(item).collect::<Vec<_>>().concat()
    ));
    let dom = Dom::build(&html);
    let list = main_list(&dom).unwrap();
    assert_eq!(dom.node(list.container).tag, "div");
    assert_eq!(list.items.len(), 6);
}

#[test]
fn a_data_tables_rows_are_no_main_list() {
    let rows: String = (0..8)
        .map(|i| format!("<tr><td>Row {i} name</td><td>value {i} here</td><td>{i}</td></tr>"))
        .collect::<Vec<_>>()
        .concat();
    let html = parse(&format!(
        "<body><table><thead><tr><th>Name</th><th>Value</th><th>N</th></tr></thead><tbody>{rows}</tbody></table></body>"
    ));
    let dom = Dom::build(&html);
    assert!(main_list(&dom).is_none());
}

#[test]
fn a_page_with_no_list_has_none() {
    let html = parse("<body><main><h1>One thing</h1><p>About it.</p></main></body>");
    let dom = Dom::build(&html);
    assert!(main_list(&dom).is_none());
}
