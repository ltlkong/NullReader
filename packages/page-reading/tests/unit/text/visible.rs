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

#[test]
fn reads_in_lines_what_each_element_is_taken_for() {
    let html = parse(
        "<body><div><h2>Price<button>Sort</button></h2><p>a<i>b</i><br>c</p>\
             <aside>left out</aside><table><tr><td>apart</td></tr></table>d</div></body>",
    );
    let dom = Dom::build(&html);
    let div = dom.node(1).el;
    let mut take = |element: ElementRef<'_>| match element.value().name() {
        "aside" => Take::Nothing,
        "table" => Take::LineEnd,
        _ => Take::Text,
    };
    assert_eq!(shown_lines(&html, div, &mut take), "Price\nSort\nab\nc\nd");
    assert_eq!(
        shown_text(&html, div, usize::MAX, &mut take),
        "Price Sort ab c d"
    );
}
