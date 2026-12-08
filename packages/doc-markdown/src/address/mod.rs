//! A page's addresses read as a browser reads them.

pub mod srcset;

use scraper::node::Element;
use scraper::{Html, Node};
use url::Url;

use crate::read::elements::html_tag;
use crate::text::is_blank;

/// The attributes an image's address is read from, in turn, before its `srcset`s
/// ([`IMAGE_SOURCE_SETS`]): the image the Markdown writes is the first of them that holds an
/// address.
pub const IMAGE_SOURCES: [&str; 6] = [
    "src",
    "data-src",
    "data-lazy-src",
    "data-original",
    "data-lazy",
    "data-url",
];

/// The attributes that hold an image's `srcset`, read after its sources ([`IMAGE_SOURCES`]), each
/// by its first candidate.
pub const IMAGE_SOURCE_SETS: [&str; 2] = ["srcset", "data-srcset"];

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
/// `page`, else that address; with no address, a `<base href>` that writes an address whole, else
/// none.
pub fn base_of(html: &Html, page: Option<&Url>) -> Option<Url> {
    let href = base_href(html).map(|href| href.trim_matches(is_blank));
    let base = match page {
        Some(page) => href.and_then(|href| page.join(href).ok()),
        None => href.and_then(|href| Url::parse(href).ok()),
    }
    .filter(|base| !matches!(base.scheme(), "data" | "javascript"));
    base.or_else(|| page.cloned())
}

/// An address the page writes, absolute against `base`, where it is an `http:` or `https:` one;
/// with no base, only one the page writes whole.
pub fn web_address(written: &str, base: Option<&Url>) -> Option<Url> {
    let written = written.trim_matches(is_blank);
    if written.is_empty() {
        return None;
    }
    absolute(written, base).filter(|address| matches!(address.scheme(), "http" | "https"))
}

/// An address a page links to, absolute against `base`, in any scheme a reader can follow; with no
/// base, only one the page writes whole.
pub fn link_address(written: &str, base: Option<&Url>) -> Option<Url> {
    let written = written.trim_matches(is_blank);
    if written.is_empty() || written.starts_with('#') {
        return None;
    }
    absolute(written, base)
        .filter(|address| !matches!(address.scheme(), "javascript" | "data" | "blob"))
}

/// The web address an element's attribute `name` holds, absolute against `base` ([`web_address`]).
pub fn address_in(element: &Element, name: &str, base: Option<&Url>) -> Option<Url> {
    element
        .attr(name)
        .and_then(|written| web_address(written, base))
}

/// An image's address, absolute against `base` ([`web_address`]).
pub fn image_address(image: &Element, base: Option<&Url>) -> Option<Url> {
    image_sources(image).find_map(|written| web_address(written, base))
}

/// How the Markdown writes an address the page writes: `address`, its reading against `base` (one
/// of [`web_address`] and [`link_address`]), absolute; with no base, one the page writes relative
/// as it writes it (neither empty nor a lone fragment), read by whoever reads the Markdown against
/// where it came from.
pub(crate) fn written_form(
    written: &str,
    base: Option<&Url>,
    address: fn(&str, Option<&Url>) -> Option<Url>,
) -> Option<String> {
    if let Some(address) = address(written, base) {
        return Some(address.into());
    }
    let written = written.trim_matches(is_blank);
    let relative = !written.is_empty()
        && !written.starts_with('#')
        && Url::parse(written) == Err(url::ParseError::RelativeUrlWithoutBase);
    (base.is_none() && relative).then(|| written.to_owned())
}

/// An image's address as the Markdown writes it ([`image_address`], [`written_form`]).
pub(crate) fn image_written(image: &Element, base: Option<&Url>) -> Option<String> {
    image_sources(image).find_map(|written| written_form(written, base, web_address))
}

/// `written` made absolute against `base`; with none, read whole.
fn absolute(written: &str, base: Option<&Url>) -> Option<Url> {
    match base {
        Some(base) => base.join(written).ok(),
        None => Url::parse(written).ok(),
    }
}

/// What an image's address is read from, in turn: its sources, then its `srcset`s' first
/// candidates, a lone fragment passed over.
fn image_sources(image: &Element) -> impl Iterator<Item = &str> {
    let srcsets = IMAGE_SOURCE_SETS
        .into_iter()
        .filter_map(|name| image.attr(name))
        .filter_map(|written| srcset::candidates(written).first().map(|first| first.url));
    IMAGE_SOURCES
        .into_iter()
        .filter_map(|name| image.attr(name))
        .chain(srcsets)
        .filter(|written| !written.trim_matches(is_blank).starts_with('#'))
}

#[cfg(test)]
#[path = "../../tests/unit/address/mod.rs"]
mod tests;
