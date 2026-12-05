use super::*;
use crate::parsers::records::outputs::records::sample::parse;

fn slots(item: &str) -> Vec<(FieldKind, String)> {
    let html = parse(&format!("<body>{item}</body>"));
    let dom = Dom::build(&html);
    item_slots(&dom, &[1])
        .into_iter()
        .map(|s| {
            let shown = match &s.value {
                Value::Text(t) => t.clone(),
                Value::Link { text, url } => format!("{text} -> {url}"),
                Value::Image { url, alt } => {
                    format!("{url} [{}]", alt.clone().unwrap_or_default())
                }
            };
            (s.kind, shown)
        })
        .collect()
}

#[test]
fn reads_a_product_card() {
    let got = slots(
        r#"<article class="product"><div class="img"><a href="/p/1"><img data-src="/i/1.jpg" src="data:image/gif;base64,AA" alt="Lamp"></a></div>
            <h3><a href="/p/1" title="Brass desk lamp with shade">Brass desk lamp ...</a></h3>
            <p class="star-rating Four"><i></i><i></i></p>
            <div class="meta"><span class="price">$12.00</span> · <span class="stock">In stock</span></div>
            <form><button>Add to basket</button></form></article>"#,
    );
    assert_eq!(
        got,
        [
            (
                FieldKind::Link,
                "Lamp -> https://example.com/p/1".to_string()
            ),
            (
                FieldKind::Image,
                "https://example.com/i/1.jpg [Lamp]".to_string()
            ),
            (FieldKind::Title, "Brass desk lamp with shade".to_string()),
            (
                FieldKind::Link,
                "Brass desk lamp with shade -> https://example.com/p/1".to_string()
            ),
            (FieldKind::Text, "Four".to_string()),
            (FieldKind::Text, "$12.00".to_string()),
            (FieldKind::Text, "In stock".to_string()),
        ]
    );
}

#[test]
fn text_blocks_keep_their_links() {
    let got = slots(
        r#"<div><p>Posted by <a href="/u/ann">ann</a> today</p><span class="age" title="2024-01-02">2 days</span> | </div>"#,
    );
    assert_eq!(
        got,
        [
            (FieldKind::Text, "Posted by ann today".to_string()),
            (
                FieldKind::Link,
                "ann -> https://example.com/u/ann".to_string()
            ),
            (FieldKind::Text, "2 days".to_string()),
        ]
    );
}
