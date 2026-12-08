//! The `feeds` parser: the feeds and sitemaps (`<link rel="sitemap">`) a page declares, in page
//! order, each once, made absolute, nothing fetched or guessed.

mod shape;

use std::collections::HashSet;

use async_trait::async_trait;
use doc_markdown::ParsedPage;
use doc_markdown::address::address_in;
use mime::Mime;
use nr_shared::model::FormatSpec;

use self::shape::{Feed, FeedFormat, FeedsPart, Sitemap};
use crate::parsers::page::{PAGE, page_json, page_of};
use crate::{Document, DocumentPage, Makes, Outputs, ParseError, Parser};
use page_reading::{elements, filled, is_declared_link, is_html_named, rel_of};

/// JSON: the feeds and sitemaps the page declares.
pub(crate) const FEEDS: FormatSpec = FormatSpec::new("feeds", "json", "application/json", true);

const MAKES: &[Makes] = &[Makes {
    format: FEEDS,
    of: PAGE,
}];

pub(crate) struct FeedsParser;

#[async_trait]
impl Parser for FeedsParser {
    fn makes(&self) -> &'static [Makes] {
        MAKES
    }

    async fn convert(
        &self,
        _doc: Document,
        page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let page = page_of(page)?;
        page_json("feeds", &FEEDS, &page, out, |page| {
            Ok(of_page(page.parsed()?).to_json())
        })
        .await
    }
}

/// The feed formats a `<link rel="alternate">` declares by its type's essence (its type and
/// subtype).
const FEED_FORMATS: &[(&str, FeedFormat)] = &[
    ("application/rss+xml", FeedFormat::Rss),
    ("application/atom+xml", FeedFormat::Atom),
    ("application/feed+json", FeedFormat::Json),
    ("application/rdf+xml", FeedFormat::Rdf),
];

/// The feeds and sitemaps of `page`.
fn of_page(page: &ParsedPage) -> FeedsPart {
    let base = page.base();
    let mut part = FeedsPart::default();
    let (mut feeds, mut sitemaps) = (HashSet::new(), HashSet::new());
    let links = elements(page.html().root_element())
        .filter(|element| is_html_named(*element, "link") && is_declared_link(page, *element));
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

/// The feed format a type declares, by its essence (`mime`).
fn format_of(declared: &str) -> Option<FeedFormat> {
    let declared: Mime = declared.trim().parse().ok()?;
    let essence = declared.essence_str();
    FEED_FORMATS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(essence))
        .map(|&(_, format)| format)
}

#[cfg(test)]
#[path = "../../../tests/unit/parsers/feeds/mod.rs"]
mod tests;
