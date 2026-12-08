use super::*;
use crate::sample::parse;

#[test]
fn indexes_body_in_preorder_without_skipped_content() {
    let html = parse(
        r#"<html><head><base href="https://cdn.example/root/"></head><body>
            <ul class="grid"><li>one <b>1</b></li><li hidden>gone</li><li>two</li></ul>
            <script>var x = 1;</script><div style="display: none">no</div><p>tail</p></body></html>"#,
    );
    let dom = Dom::build(&html);
    let tags: Vec<&str> = (0..dom.len()).map(|i| dom.node(i).tag).collect();
    assert_eq!(tags, ["body", "ul", "li", "b", "li", "p"]);
    assert_eq!(
        dom.base().map(Url::as_str),
        Some("https://cdn.example/root/")
    );
    assert_eq!(dom.node(1).end, 5);
    assert_eq!(dom.node(1).text_len, "one1two".len());
    assert_eq!(dom.node(0).text_len, "one1twotail".len());
    assert_eq!(dom.lca(3, 4), 1);
    assert_eq!(dom.branch_below(1, 3), 2);
    assert_eq!(dom.readable_path(1), "html>body>ul.grid>");
}

#[test]
fn long_paths_are_shortened() {
    let html = parse(&format!(
        "<body>{}<ul class='deep'></ul></body>",
        "<div>".repeat(40)
    ));
    let dom = Dom::build(&html);
    let path = dom.readable_path(dom.len() - 1);
    assert_eq!(
        path,
        format!(
            "html>body>\u{2026}>{}ul.deep>",
            "div>".repeat(MAX_PATH_STEPS - 4)
        )
    );
}
