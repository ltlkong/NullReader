use std::collections::HashSet;

use super::*;
use crate::sample::parse;

/// The share of the paths of both that each page has.
fn alike(one: &[u32], other: &[u32]) -> f64 {
    let one: HashSet<u32> = one.iter().copied().collect();
    let other: HashSet<u32> = other.iter().copied().collect();
    one.intersection(&other).count() as f64 / one.union(&other).count() as f64
}

fn paths_of(html: &str) -> Vec<u32> {
    tag_paths(&parse(html))
}

fn listing(items: usize) -> String {
    let item = |n: usize| {
        format!(
            "<li class=\"card-{n}\"><h3><a href=\"/p/{n}\">Product {n} with a name</a></h3>\
             <p>A line of text about product {n}</p><span>${n}.00</span></li>"
        )
    };
    format!(
        "<body><header><nav><a href=\"/\">Home</a></nav></header><main><h1>Products</h1>\
         <ul class=\"grid\">{}</ul></main><footer><p>Shop</p></footer></body>",
        (1..=items).map(item).collect::<Vec<_>>().concat()
    )
}

#[test]
fn a_path_is_a_set_member_whatever_the_count() {
    assert_eq!(paths_of(&listing(3)), paths_of(&listing(50)));
}

#[test]
fn tags_alone_make_a_path_and_inline_elements_no_level() {
    let one = paths_of("<body><div class=\"a1\"><p><b><i>x</i></b> y</p></div></body>");
    let other = paths_of("<body><div class=\"z9\" id=\"q\"><p>x <span>y</span></p></div></body>");
    assert_eq!(one, other);
    assert_eq!(one.len(), 3, "body, body/div, body/div/p");
}

#[test]
fn what_the_markup_hides_and_holds_no_structure_is_no_path() {
    let shown = paths_of("<body><div><p>x</p></div></body>");
    let more = paths_of(
        "<body><div><p>x</p><section hidden><h2>y</h2></section><script>z()</script>\
         <template><table><tr><td>t</td></tr></template></div></body>",
    );
    assert_eq!(shown, more);
}

#[test]
fn a_data_table_is_one_step_of_what_it_is() {
    let rows = |n: usize| {
        (0..n)
            .map(|i| format!("<tr><td>{i}</td><td>row {i}</td></tr>"))
            .collect::<Vec<_>>()
            .concat()
    };
    let table = |n: usize| {
        format!(
            "<body><table><thead><tr><th>N</th><th>Name</th></tr></thead><tbody>{}</tbody></table></body>",
            rows(n)
        )
    };
    assert_eq!(paths_of(&table(2)), paths_of(&table(40)));
    assert_eq!(
        paths_of(&table(2)).len(),
        2,
        "body, body/table[2 columns, head]"
    );
}

#[test]
fn a_list_page_and_a_page_of_one_thing_differ_by_the_main_list() {
    let story = "<body><header><nav><a href=\"/\">Home</a></nav></header><main><h1>Products</h1>\
         <ul class=\"grid\"><li><h3><a href=\"/p/1\">Product 1 with a name</a></h3>\
         <p>A line of text about product 1</p><span>$1.00</span></li></ul></main>\
         <footer><p>Shop</p></footer></body>";
    let list = paths_of(&listing(10));
    let one = paths_of(story);
    assert!(
        list.len() > one.len(),
        "the main list adds where it hangs and its items' shape"
    );
    assert!(alike(&list, &one) < 1.0, "the same skeleton, but no list");
    assert_eq!(alike(&list, &paths_of(&listing(4))), 1.0);
}
