//! The page side the records tell the shared reading of a page's lists.

use page_reading::{Context, Dom, PageSide};

use crate::parsers::records::sample::{parse, url};

#[test]
fn flags_the_frame_and_the_notices_the_page_side_tells() {
    let html = parse(
        r#"<body><div class="has-navbar"><main><ul><li>content</li></ul><p>much more content here</p></main>
            <nav><ul><li>a</li></ul></nav><div class="site-menu"><ul><li>m</li></ul></div>
            <div id="onetrust-banner"><ul><li>c</li></ul></div><div class="card-header">h</div>
            <div id="cookie-consent"><ul><li>k</li></ul></div>
            <div class="backdrop"><div role="dialog"><ul><li>d</li></ul><p>We use cookies.</p></div></div></div></body>"#,
    );
    let dom = Dom::build(&html);
    let leaving =
        crate::page::pages::pages_with_list("###onetrust-banner\n").leaving_out(Some(&url()));
    let ctx = Context::new(&dom, &mut leaving.page(&html));
    let by_tag = |tag: &str, nth: usize| {
        (0..dom.len())
            .filter(|&i| dom.node(i).tag == tag)
            .nth(nth)
            .unwrap()
    };
    assert!(
        !ctx.excluded(by_tag("li", 0)),
        "page wrapper named navbar is not chrome"
    );
    assert!(ctx.excluded(by_tag("li", 1)), "inside nav");
    assert!(
        !ctx.excluded(by_tag("li", 2)),
        "a class's words tell nothing: the frame is the page side's"
    );
    assert!(ctx.excluded(by_tag("li", 3)), "a notice the lists name");
    assert!(!ctx.excluded(by_tag("div", 3)), "card-header is content");
    assert!(
        !ctx.excluded(by_tag("li", 4)),
        "a name no list gives is no notice"
    );
    assert!(ctx.excluded(by_tag("li", 5)), "a dialog over the page");
}

#[test]
fn tells_a_pagers_label_by_the_seeds_words() {
    let html = parse("<body><p>page</p></body>");
    let leaving = crate::page::pages::pages().leaving_out(Some(&url()));
    let side = leaving.page(&html);
    for label in ["next", "previous", "weiter", "下一页"] {
        assert!(side.is_pager_label(label), "{label}");
    }
    for label in ["next steps", "1", "real item"] {
        assert!(!side.is_pager_label(label), "{label}");
    }
}
