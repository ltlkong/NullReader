//! `links`: every page the page links to, once (fragments ignored), in first link order, with its
//! first label, `rel` tokens, places, site and its pager relation, plus the next and previous page.

mod shape;
mod written;

use std::collections::HashMap;

use crate::PageReading;
use html_markdown::ParsedPage;
use nr_shared::site::{page_address, same_site};
use url::Url;

pub(crate) use self::shape::LinksPart;
use self::shape::{Link, Paging, Site};
use self::written::{WrittenLink, written};

/// The links of `page`, with what `reading`, the page side's reading of it, says of them.
pub(crate) fn of_page(page: &ParsedPage, reading: &mut PageReading<'_>) -> LinksPart {
    let written = written(page, reading);
    let here = page_address(page.url().clone());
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
        let paging = if url == here {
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
            let site = if same_site(&url, page) {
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
#[path = "../../../../../tests/unit/parsers/links/outputs/links/mod.rs"]
mod tests;
