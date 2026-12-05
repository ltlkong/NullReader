//! `feeds`: feeds and sitemaps (`<link rel="sitemap">`) the page declares, in page order,
//! deduplicated and made absolute.

mod shape;

use std::collections::HashSet;

use html_markdown::address::address_in;
use html_markdown::{Element, ParsedPage};
use mime::Mime;
use scraper::ElementRef;

pub(crate) use self::shape::FeedsPart;
use self::shape::{Feed, FeedFormat, Sitemap};
use page_reading::{elements, is_html_named, rel_of};

/// The feed formats a `<link rel="alternate">` declares by its type's essence (its type and
/// subtype).
const FEED_FORMATS: &[(&str, FeedFormat)] = &[
    ("application/rss+xml", FeedFormat::Rss),
    ("application/atom+xml", FeedFormat::Atom),
    ("application/feed+json", FeedFormat::Json),
    ("application/rdf+xml", FeedFormat::Rdf),
];

/// The feeds and sitemaps of `page`.
pub(crate) fn of_page(page: &ParsedPage) -> FeedsPart {
    let base = page.base();
    let mut part = FeedsPart::default();
    let (mut feeds, mut sitemaps) = (HashSet::new(), HashSet::new());
    let links = elements(page.html().root_element())
        .filter(|element| is_html_named(*element, "link") && declared(page, *element));
    for link in links {
        let Some(url) = address_in(link.value(), "href", base) else {
            continue;
        };
        let rel = rel_of(link);
        let declared = filled(link, "type");
        let format = declared.as_deref().and_then(format_of);
        if let Some(format) = format
            && rel.iter().any(|token| token == "alternate")
            && feeds.insert(url.clone())
        {
            part.feeds.push(Feed {
                url: url.to_string(),
                format,
                title: filled(link, "title"),
            });
        }
        if rel.iter().any(|token| token == "sitemap") && sitemaps.insert(url.clone()) {
            part.sitemaps.push(Sitemap {
                url: url.into(),
                r#type: declared,
            });
        }
    }
    part
}

/// Whether the page declares `link`: it stands in its head, or in what it shows of its body.
fn declared(page: &ParsedPage, link: ElementRef<'_>) -> bool {
    link.parent()
        .and_then(ElementRef::wrap)
        .is_some_and(|parent| is_html_named(parent, "head") || page.shows(Element::from(parent)))
}

/// The feed format a type declares, by its essence (`mime`).
fn format_of(declared: &str) -> Option<FeedFormat> {
    let declared: Mime = declared.trim().parse().ok()?;
    let essence = declared.essence_str();
    FEED_FORMATS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(essence))
        .map(|&(_, format)| format)
}

/// An attribute as written, trimmed; none for none or an empty one.
fn filled(element: ElementRef<'_>, name: &str) -> Option<String> {
    element
        .attr(name)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/feeds/outputs/feeds/mod.rs"]
mod tests;
