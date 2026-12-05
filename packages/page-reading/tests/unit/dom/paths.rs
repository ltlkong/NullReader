use super::*;
use crate::sample::parse;

#[test]
fn same_template_is_similar_different_is_not() {
    let html = parse(
        r#"<body><div id="c">
            <div class="card"><h3><a href="/a">A</a></h3><span class="price">1</span></div>
            <div class="card"><h3><a href="/b">B</a></h3><span class="price">2</span><em>new</em></div>
            <form><input name="q"><button>Go</button></form>
            </div></body>"#,
    );
    let dom = Dom::build(&html);
    let paths = PathSets::compute(&dom);
    let kids = &dom.node(1).children;
    let (a, b, form) = (paths.get(kids[0]), paths.get(kids[1]), paths.get(kids[2]));
    // card: card, card/h3, card/h3/a, card/span (4) vs the same plus card/em (5).
    assert_eq!(a.len(), 4);
    assert!((jaccard(a, b) - 0.8).abs() < 1e-9);
    assert_eq!(jaccard(a, form), 0.0);
    assert_eq!(paths.union(&[kids[0], kids[1]]).len(), 5);
}
