use html_markdown::Selector;

use super::*;
use crate::sample::parse;

/// A page side that leaves out the frame `frame` names and the notices `notices` names, whose
/// pager's words are `next` and `previous`.
struct Side {
    frame: Selector,
    notices: Selector,
}

impl PageSide for Side {
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
        if element.matches(&self.frame) {
            Some(Reason::Frame)
        } else {
            element.matches(&self.notices).then_some(Reason::Notice)
        }
    }

    fn is_pager_label(&self, label: &str) -> bool {
        matches!(label, "next" | "previous")
    }
}

fn side() -> Side {
    Side {
        frame: Selector::parse("nav, .site-menu").unwrap(),
        notices: Selector::parse("#onetrust-banner, [role=dialog]").unwrap(),
    }
}

fn children_items(dom: &Dom<'_>, parent: usize) -> Vec<Item> {
    dom.node(parent).children.iter().map(|&c| vec![c]).collect()
}

#[test]
fn excludes_what_the_page_side_leaves_out() {
    let html = parse(
        r#"<body><div class="has-navbar"><main><ul><li>content</li></ul><p>much more content here</p></main>
            <nav><ul><li>a</li></ul></nav><div class="site-menu"><ul><li>m</li></ul></div>
            <div id="onetrust-banner"><ul><li>c</li></ul></div><div class="card-header">h</div>
            <div id="cookie-consent"><ul><li>k</li></ul></div>
            <div class="backdrop"><div role="dialog"><ul><li>d</li></ul><p>We use cookies.</p></div></div></div></body>"#,
    );
    let dom = Dom::build(&html);
    let ctx = Context::new(&dom, &mut side());
    let by_tag = |tag: &str, nth: usize| {
        (0..dom.len())
            .filter(|&i| dom.node(i).tag == tag)
            .nth(nth)
            .unwrap()
    };
    assert!(
        !ctx.excluded(by_tag("li", 0)),
        "a page wrapper the page side does not tell is content"
    );
    assert!(ctx.excluded(by_tag("li", 1)), "inside the frame");
    assert!(ctx.excluded(by_tag("li", 2)), "the frame by a class");
    assert!(
        ctx.excluded(by_tag("li", 3)),
        "a notice the page side tells"
    );
    assert!(!ctx.excluded(by_tag("div", 3)), "card-header is content");
    assert!(
        !ctx.excluded(by_tag("li", 4)),
        "a name the page side does not tell is no notice"
    );
    assert!(ctx.excluded(by_tag("li", 5)), "a dialog over the page");
}

#[test]
fn recognises_prose_pagers_and_records() {
    let html = parse(
        "<body><div><p>One <a href='/x'>link</a>.</p><p>Two.</p><h2>Three</h2></div>\
             <ul><li><a href='/p/1'>1</a></li><li><a href='/p/2'>2</a></li><li><a href='/p/3'>Next ›</a></li></ul>\
             <ul><li>plain</li><li>bullets</li><li>here</li></ul>\
             <ul><li><a href='/a'>Real item</a> by x</li><li><a href='/b'>Other item</a></li><li><a href='/c'>Third</a></li></ul></body>",
    );
    let dom = Dom::build(&html);
    let side = side();
    let lists: Vec<Vec<Item>> = dom
        .node(0)
        .children
        .iter()
        .map(|&p| children_items(&dom, p))
        .collect();
    assert!(is_running_text(&dom, &lists[0]));
    assert!(is_pagination(&dom, &lists[1], &side));
    assert!(is_running_text(&dom, &lists[2]));
    assert!(!is_running_text(&dom, &lists[3]) && !is_pagination(&dom, &lists[3], &side));
    assert!(!is_empty(&dom, &lists[3]));
}
