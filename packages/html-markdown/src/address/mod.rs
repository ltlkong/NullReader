//! A page's addresses read as a browser reads them.

pub mod srcset;

use scraper::node::Element;
use scraper::{Html, Node};
use url::Url;

use crate::read::elements::html_tag;
use crate::text::is_blank;

/// The attributes an image's address is read from, in turn, before its `srcset`s.
const IMAGE_SOURCES: [&str; 6] = [
    "src",
    "data-src",
    "data-lazy-src",
    "data-original",
    "data-lazy",
    "data-url",
];

/// The `href` of a parsed document's first `<base>` that has one.
pub fn base_href(html: &Html) -> Option<&str> {
    html.tree
        .root()
        .descendants()
        .find_map(|node| match node.value() {
            Node::Element(element) if html_tag(element) == "base" => element.attr("href"),
            _ => None,
        })
}

/// The page's base: its first `<base href>` ([`base_href`]) resolved against the page's address
/// `page`.
pub fn base_of(html: &Html, page: &Url) -> Url {
    base_href(html)
        .and_then(|href| page.join(href.trim_matches(is_blank)).ok())
        .filter(|base| !matches!(base.scheme(), "data" | "javascript"))
        .unwrap_or_else(|| page.clone())
}

/// An address the page writes, absolute against `base`, where it is an `http:` or `https:` one.
pub fn web_address(written: &str, base: &Url) -> Option<Url> {
    let written = written.trim_matches(is_blank);
    if written.is_empty() {
        return None;
    }
    base.join(written)
        .ok()
        .filter(|address| matches!(address.scheme(), "http" | "https"))
}

/// An address a page links to, absolute against `base`, in any scheme a reader can follow.
pub fn link_address(written: &str, base: &Url) -> Option<Url> {
    let written = written.trim_matches(is_blank);
    if written.is_empty() || written.starts_with('#') {
        return None;
    }
    base.join(written)
        .ok()
        .filter(|address| !matches!(address.scheme(), "javascript" | "data" | "blob"))
}

/// The web address an element's attribute `name` holds, absolute against `base` ([`web_address`]).
pub fn address_in(element: &Element, name: &str, base: &Url) -> Option<Url> {
    element
        .attr(name)
        .and_then(|written| web_address(written, base))
}

/// An image's address, absolute against `base`.
pub fn image_address(image: &Element, base: &Url) -> Option<Url> {
    let srcsets = ["srcset", "data-srcset"]
        .into_iter()
        .filter_map(|name| image.attr(name))
        .filter_map(|written| srcset::candidates(written).first().map(|first| first.url));
    IMAGE_SOURCES
        .into_iter()
        .filter_map(|name| image.attr(name))
        .chain(srcsets)
        .filter(|written| !written.trim_matches(is_blank).starts_with('#'))
        .find_map(|written| web_address(written, base))
}

#[cfg(test)]
#[path = "../../tests/unit/address/mod.rs"]
mod tests;
