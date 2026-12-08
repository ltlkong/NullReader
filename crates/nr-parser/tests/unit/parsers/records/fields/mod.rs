use super::*;
use crate::parsers::records::sample::{parse, seed};

#[test]
fn aligns_cards_with_missing_fields() {
    let card = |n: u32, price: bool| {
        format!(
            "<li class='card'><a href='/p/{n}'><img src='/i/{n}.jpg' alt='P{n}'></a><h3><a href='/p/{n}'>Product {n}</a></h3>{}</li>",
            if price {
                format!("<span class='price'>${n}.00</span>")
            } else {
                String::new()
            }
        )
    };
    let body: String = (1..=4).map(|n| card(n, n != 3)).collect();
    let html = parse(&format!("<body><ul>{body}</ul></body>"));
    let dom = Dom::build(&html);
    let items: Vec<Item> = dom.node(1).children.iter().map(|&c| vec![c]).collect();
    let (fields, records) = from_items(&dom, &items, &seed());
    let names: Vec<(&str, FieldKind, f64)> = fields
        .iter()
        .map(|f| (f.name.as_str(), f.kind, f.present))
        .collect();
    assert_eq!(
        names,
        [
            ("image", FieldKind::Image, 1.0),
            ("title", FieldKind::Title, 1.0),
            ("link", FieldKind::Link, 1.0),
            ("price", FieldKind::Text, 0.75)
        ]
    );
    assert_eq!(records[2].get("price"), None);
    assert_eq!(records[1].get("price"), Some(&Value::Text("$2.00".into())));
    assert_eq!(
        records[0].get("link").and_then(Value::url),
        Some("https://example.com/p/1")
    );
}

#[test]
fn long_main_link_text_becomes_the_title() {
    let row = |n: u32| {
        format!(
            "<tr><td><a href='/s/{n}'>A story headline number {n}</a> <span class='score'>{n} points</span></td></tr>"
        )
    };
    let body: String = (1..=3).map(row).collect();
    let html = parse(&format!(
        "<body><table><tbody>{body}</tbody></table></body>"
    ));
    let dom = Dom::build(&html);
    let tbody = dom.node(1).children[0];
    let items: Vec<Item> = dom.node(tbody).children.iter().map(|&c| vec![c]).collect();
    let (fields, records) = from_items(&dom, &items, &seed());
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["title", "link", "score"]);
    assert_eq!(
        records[0].get("title"),
        Some(&Value::Text("A story headline number 1".into()))
    );
}
