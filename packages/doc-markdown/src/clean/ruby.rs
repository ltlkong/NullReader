//! Ruby bases and annotations written with their HTML relationships and language hints.

use std::fmt::Write as _;

use scraper::node::Element;

use crate::text::html_literal;
use crate::tree::Kind;

pub(super) fn kind<'a>(tag: &str, element: &Element) -> Kind<'a> {
    let closing = match tag {
        "ruby" => "</ruby>",
        "rb" => "</rb>",
        "rt" => "</rt>",
        "rtc" => "</rtc>",
        "rp" => "</rp>",
        _ => unreachable!("a ruby tag"),
    };
    let mut opening = format!("<{tag}");
    for name in ["lang", "dir", "rbspan"] {
        if let Some(value) = element.attr(name) {
            write!(opening, " {name}=\"").expect("writes to a string");
            html_literal(&mut opening, value);
            opening.push('"');
        }
    }
    opening.push('>');
    Kind::InlineTag { opening, closing }
}
