use super::*;
use crate::sample::parse;

fn runs_of(body: &str) -> Vec<(usize, usize)> {
    let html = parse(&format!("<body><div id='p'>{body}</div></body>"));
    let dom = Dom::build(&html);
    let paths = PathSets::compute(&dom);
    runs_under(&dom, &paths, 1)
        .iter()
        .map(|r| (r.width, r.items.len()))
        .collect()
}

#[test]
fn single_node_items() {
    let card = "<div class='c'><h3><a href='/x'>T</a></h3><span>1</span></div>";
    let html = format!("<h1>Shop</h1>{}<p class='pager'>more</p>", card.repeat(5));
    assert_eq!(runs_of(&html), [(1, 5)]);
}

#[test]
fn two_node_items() {
    let result =
        "<h3><a href='/r'>Result</a></h3><div class='s'><p>snippet</p><cite>x.com</cite></div>";
    assert_eq!(runs_of(&result.repeat(4)), [(2, 4)]);
}

#[test]
fn unrelated_siblings_make_no_run() {
    assert!(
        runs_of(
            "<header><a>x</a></header><main><p>a</p></main><footer><ul><li>f</li></ul></footer>"
        )
        .is_empty()
    );
}

#[test]
fn same_class_is_alike_whatever_the_content() {
    let html = "<div class='post'><p>a</p></div><div class='post'><img src='i'><ul><li>x</li></ul></div>\
                    <div class='post'><table><tr><td>t</td></tr></table></div>";
    assert_eq!(runs_of(html), [(1, 3)]);
}
