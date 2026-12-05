use super::*;
use crate::dom::Dom;
use crate::sample::parse;

#[test]
fn reads_like_a_browser() {
    let html = parse(
        "<body><div>Fish &amp;\n  <b>chips</b><div>Next</div>line<br>two<span hidden>x</span>\
             <script>no()</script></div></body>",
    );
    let dom = Dom::build(&html);
    let div = dom.node(1).el;
    assert_eq!(visible_text(&html, div), "Fish & chips Next line two");
    assert_eq!(direct_text(div), "Fish & line two");
    assert_eq!(bounded_text(&html, div, 4), "Fish\u{2026}");
}
