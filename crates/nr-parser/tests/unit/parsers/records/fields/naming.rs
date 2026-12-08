use super::*;
use crate::parsers::records::sample::{parse, seed};

#[test]
fn hints_from_markup() {
    let html = parse(
        r#"<body><li class="comment"><span itemprop="ratingValue">4</span><b data-testid="unit-price">1</b>
            <time>today</time><div class="productPrice"><span>9</span></div><span class="sitebit">x</span>
            <a class="hnuser">u</a><span class="subtitle">s</span><span>plain</span></li></body>"#,
    );
    let dom = Dom::build(&html);
    let seed = seed();
    let hint = |i: usize| markup_hint(&dom, i, 1, &seed);
    let tags: Vec<_> = (0..dom.len()).map(|i| dom.node(i).tag).collect();
    assert_eq!(
        tags,
        [
            "body", "li", "span", "b", "time", "div", "span", "span", "a", "span", "span"
        ]
    );
    assert_eq!(hint(2).as_deref(), Some("ratingvalue"));
    assert_eq!(hint(3).as_deref(), Some("unit_price"));
    assert_eq!(hint(4).as_deref(), Some("date"));
    assert_eq!(hint(6).as_deref(), Some("price"));
    assert_eq!(hint(7), None);
    assert_eq!(hint(8).as_deref(), Some("author"));
    assert_eq!(hint(9).as_deref(), Some("subtitle"));
    assert_eq!(
        hint(10),
        None,
        "the item root's class names the record, not the field"
    );
}

#[test]
fn hints_from_preceding_labels() {
    let html = parse(
        r#"<body><div><span>12 points</span> by <a href="/u">ann</a> | Ships from: <b>Lyon</b> Sold: <i>4</i></div></body>"#,
    );
    let dom = Dom::build(&html);
    let seed = seed();
    let hint = |i: usize| markup_hint(&dom, i, 1, &seed);
    assert_eq!(hint(3).as_deref(), Some("author"));
    assert_eq!(hint(4).as_deref(), Some("ships_from"));
    assert_eq!(hint(5).as_deref(), Some("sold"));
    assert_eq!(hint(2), None);
}

#[test]
fn canonical_hinted_and_positional_names() {
    let spec = |kind, hint: Option<&str>, main_link| ColumnSpec {
        kind,
        hint: hint.map(str::to_string),
        main_link,
    };
    let names = name_columns(&[
        spec(FieldKind::Image, None, false),
        spec(FieldKind::Title, None, false),
        spec(FieldKind::Link, Some("title"), true),
        spec(FieldKind::Text, Some("price"), false),
        spec(FieldKind::Text, Some("price"), false),
        spec(FieldKind::Text, None, false),
        spec(FieldKind::Image, None, false),
    ]);
    let names: Vec<&str> = names.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "image", "title", "link", "price", "price_2", "field_6", "field_7"
        ]
    );
    let headers = name_headers(
        &[
            "Name".into(),
            String::new(),
            "Unit price".into(),
            "Name".into(),
        ],
        &seed(),
    );
    assert_eq!(
        headers,
        [
            ("name".into(), NamedBy::Header),
            ("field_2".into(), NamedBy::Position),
            ("unit_price".into(), NamedBy::Header),
            ("name_2".into(), NamedBy::Header),
        ]
    );
}
