//! An element whose selector broke is found again by its trace.

use scraper::Html;

use super::*;

/// A product's price, its class `price`.
const PRODUCT: &str = r#"<html><body><div class="product">
<h1 class="title">Blue lamp</h1>
<span class="price" data-currency="usd">$25</span>
<span class="stock">In stock</span>
</div></body></html>"#;

/// The same page after the site renamed the price's class, at another price.
const RENAMED: &str = r#"<html><body><div class="product">
<h1 class="title">Blue lamp</h1>
<span class="cost" data-currency="usd">$30</span>
<span class="stock">In stock</span>
</div></body></html>"#;

/// The same page without its price.
const PRICELESS: &str = r#"<html><body><div class="product">
<h1 class="title">Blue lamp</h1>
<span class="stock">In stock</span>
</div></body></html>"#;

/// The first element of `dom` that `css` matches.
fn element(dom: &NodeTable<'_>, css: &str) -> u32 {
    let selector = scraper::Selector::parse(css).unwrap();
    dom.elements()
        .find(|&n| {
            dom.element(n)
                .is_some_and(|element| selector.matches(&element))
        })
        .unwrap()
}

/// The trace of the element `css` finds on `page`.
fn trace_on(page: &str, css: &str) -> ElementTrace {
    let html = Html::parse_document(page);
    let dom = NodeTable::of(&html);
    Likeness::new(&dom).trace_of(element(&dom, css))
}

#[test]
fn a_trace_keeps_the_element_its_place_and_its_neighbours() {
    let trace = trace_on(PRODUCT, ".price");
    assert_eq!(trace.tag, "span");
    assert_eq!(trace.text, "$25");
    assert_eq!(trace.path, "html body div span");
    // The body is the root's second child, the price its div's second.
    assert_eq!(trace.place, "1.0.1");
    assert_eq!(trace.siblings, "h1 span");
    assert_eq!(trace.parent.unwrap().tag, "div");
}

#[test]
fn an_element_its_selector_lost_is_found_again_by_its_trace() {
    let trace = trace_on(PRODUCT, ".price");
    let html = Html::parse_document(RENAMED);
    let dom = NodeTable::of(&html);
    let best = Likeness::new(&dom).most_alike(&trace).unwrap();
    assert_eq!(best.element, element(&dom, ".cost"));
    assert!(best.is_refound(), "{best:?}");
}

#[test]
fn a_neighbour_is_not_taken_for_an_element_that_is_gone() {
    // Its neighbour now stands at its place.
    let trace = trace_on(PRODUCT, ".price");
    let html = Html::parse_document(PRICELESS);
    let dom = NodeTable::of(&html);
    let best = Likeness::new(&dom).most_alike(&trace).unwrap();
    assert_eq!(best.element, element(&dom, ".stock"));
    assert!(!best.is_refound(), "{best:?}");

    // An item of a list, gone: its like neighbours are about as alike.
    let trace = trace_on(
        r#"<ul class="menu"><li class="item" data-id="1">One</li><li class="item" data-id="2">Two</li><li class="item" data-id="3">Three</li></ul>"#,
        r#"[data-id="2"]"#,
    );
    let html = Html::parse_document(
        r#"<ul class="menu"><li class="item" data-id="1">One</li><li class="item" data-id="3">Three</li></ul>"#,
    );
    let dom = NodeTable::of(&html);
    let best = Likeness::new(&dom).most_alike(&trace).unwrap();
    assert!(!best.is_refound(), "{best:?}");
}

#[test]
fn elements_like_one_are_its_list_items() {
    let html = Html::parse_document(
        r#"<ul><li class="item a">1</li><li class="item a">2</li><li class="more">more</li></ul><ol><li class="item a">3</li></ol>"#,
    );
    let dom = NodeTable::of(&html);
    let likeness = Likeness::new(&dom);
    let first = element(&dom, "li");
    let like = likeness.of_kind(&likeness.kind_of(first), 1000);
    // Not the list's other control, nor an item of another kind of list.
    assert_eq!(like.len(), 2);
    assert_eq!(like[0], first);
    assert_eq!(likeness.of_kind(&likeness.kind_of(first), 1), vec![first]);
}
