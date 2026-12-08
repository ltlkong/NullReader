//! The `links` parser: every page a page links to, once (fragments ignored), in first link order,
//! with its first label, `rel` tokens, places, site and its pager relation, plus the next and
//! previous page.

mod shape;
mod written;

use std::collections::HashMap;

use async_trait::async_trait;
use doc_markdown::ParsedPage;
use nr_shared::model::FormatSpec;
use nr_shared::site::{page_address, same_site};
use url::Url;

use self::shape::{Link, LinksPart, Paging, Site};
use self::written::{WrittenLink, written};
use crate::parsers::page::{PAGE, page_json, page_of};
use crate::{Document, DocumentPage, Makes, OnePage, Outputs, ParseError, Parser};

/// JSON: every page the page links to, once, with where its links stand, and the next and previous
/// page.
pub(crate) const LINKS: FormatSpec = FormatSpec::new("links", "json", "application/json", true);

const MAKES: &[Makes] = &[Makes {
    format: LINKS,
    of: PAGE,
}];

pub(crate) struct LinksParser;

#[async_trait]
impl Parser for LinksParser {
    fn makes(&self) -> &'static [Makes] {
        MAKES
    }

    async fn convert(
        &self,
        doc: Document,
        page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let page = page_of(page)?;
        let pages = doc.pages;
        page_json("links", &LINKS, &page, out, move |page| {
            let parsed = page.parsed()?;
            let leaving = pages.leaving_out(parsed.url());
            Ok(of_page(parsed, &mut leaving.page(parsed)).to_json())
        })
        .await
    }
}

/// The links of `page`, with what `one`, its page side, says of them. On a page
/// with no address (a file uploaded), the links it writes whole alone, each `external`: nothing is
/// the page's own site.
fn of_page(page: &ParsedPage, one: &mut OnePage<'_>) -> LinksPart {
    let written = written(page, one);
    let here = page.url().cloned().map(page_address);
    let page = page.url();
    let mut links: Vec<Link> = Vec::new();
    let mut by_address: HashMap<Url, usize> = HashMap::new();
    for WrittenLink {
        url,
        label,
        rel,
        place,
        paging,
    } in written.links
    {
        let url = page_address(url);
        let paging = if Some(&url) == here.as_ref() {
            None
        } else {
            paging.map(|paging| match paging {
                crate::Paging::Next => Paging::Next,
                crate::Paging::Previous => Paging::Previous,
            })
        };
        let at = if let Some(&at) = by_address.get(&url) {
            at
        } else {
            let site = if page.is_some_and(|page| same_site(&url, page)) {
                Site::Internal
            } else {
                Site::External
            };
            links.push(Link {
                url: url.as_str().to_string(),
                text: String::new(),
                rel: Vec::new(),
                site,
                places: Vec::new(),
                paging: None,
            });
            by_address.insert(url, links.len() - 1);
            links.len() - 1
        };
        // Each further link to the page gives what the page has none of yet.
        let kept = &mut links[at];
        if kept.text.is_empty() {
            kept.text = label;
        }
        for token in rel {
            if !kept.rel.contains(&token) {
                kept.rel.push(token);
            }
        }
        if !kept.places.contains(&place) {
            kept.places.push(place);
        }
        kept.paging = kept.paging.or(paging);
    }
    let first = |declared: Option<Url>, paging: Paging| -> Option<String> {
        declared.map(String::from).or_else(|| {
            links
                .iter()
                .find(|link| link.paging == Some(paging))
                .map(|link| link.url.clone())
        })
    };
    let next = first(written.next, Paging::Next);
    let previous = first(written.previous, Paging::Previous);
    LinksPart {
        links,
        next,
        previous,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/parsers/links/mod.rs"]
mod tests;
