use super::*;
use crate::lists::find_runs;
use crate::sample::parse;

fn lists_of(body: &str) -> Vec<(String, usize)> {
    let html = parse(&format!("<body>{body}</body>"));
    let dom = Dom::build(&html);
    let paths = PathSets::compute(&dom);
    let runs = find_runs(&dom, &paths);
    let wrappers = wrappers(&dom, &runs);
    join(&dom, &paths, runs)
        .into_iter()
        .filter(|l| l.items.len() >= 3 && !is_wrapper_list(l, &wrappers))
        .map(|l| (dom.readable_path(l.container), l.items.len()))
        .collect()
}

#[test]
fn joins_columns_and_drops_the_column_list() {
    let article = "<article><h2><a href='/a'>Headline here</a></h2><p>Summary text.</p></article>";
    let col = format!("<div class='col'>{}</div>", article.repeat(2));
    let body = format!("<div class='row'>{}</div>", col.repeat(3));
    assert_eq!(lists_of(&body), [("html>body>div.row>".to_string(), 6)]);
}

#[test]
fn does_not_join_sublists_of_records() {
    let card = "<li class='card'><h3><a href='/p'>Product name</a></h3><p>A long description of it.</p>\
                    <ul class='tags'><li><a href='/t'>x</a></li><li><a href='/t'>y</a></li></ul></li>";
    let body = format!("<ul class='grid'>{}</ul>", card.repeat(4));
    assert_eq!(lists_of(&body), [("html>body>ul.grid>".to_string(), 4)]);
}
