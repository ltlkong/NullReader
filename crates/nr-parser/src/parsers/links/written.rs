//! A page's links as its HTML writes them.

use crate::{FramePart, OnePage, PageLink, Paging};
use doc_markdown::address::web_address;
use doc_markdown::{Element, ParsedPage};
use scraper::ElementRef;
use url::Url;

use super::shape::Place;
use page_reading::{Take, collapsed, elements, is_declared_link, is_html, rel_of, shown_text};

/// A link as the page writes it.
#[derive(Debug)]
pub(super) struct WrittenLink {
    /// Its address, absolute.
    pub url: Url,
    pub label: String,
    /// Its `rel` tokens, lower case, as written.
    pub rel: Vec<String>,
    pub place: Place,
    /// The page it leads to beside this one, by its marking or its label.
    pub paging: Option<Paging>,
}

/// A page's links, and the next and previous page its `<link rel>` declares.
#[derive(Debug)]
pub(super) struct Written {
    pub links: Vec<WrittenLink>,
    pub next: Option<Url>,
    pub previous: Option<Url>,
}

/// The links `page` writes; `one` is its page side.
pub(super) fn written(page: &ParsedPage, one: &mut OnePage<'_>) -> Written {
    let base = page.base();
    let mut found: Vec<(ElementRef<'_>, Url, Vec<String>)> = Vec::new();
    let (mut next, mut previous) = (None, None);
    for element in elements(page.html().root_element()) {
        if !is_html(element) {
            continue;
        }
        match element.value().name() {
            "a" | "area" if page.shows(Element::from(element)) => {
                if let Some(url) = element
                    .attr("href")
                    .and_then(|href| web_address(href, base))
                {
                    found.push((element, url, rel_of(element)));
                }
            }
            "link" if is_declared_link(page, element) => {
                let declared = match Paging::of_rel(rel_of(element).iter().map(String::as_str)) {
                    Some(Paging::Next) => &mut next,
                    Some(Paging::Previous) => &mut previous,
                    None => continue,
                };
                if declared.is_none() {
                    *declared = web_address(element.attr("href").unwrap_or(""), base);
                }
            }
            _ => {}
        }
    }
    let labels: Vec<String> = found
        .iter()
        .map(|(element, ..)| label_of(page, *element, one))
        .collect();
    let asked: Vec<PageLink<'_>> = found
        .iter()
        .zip(&labels)
        .map(|((element, _, rel), label)| PageLink {
            element: Element::from(*element),
            label,
            rel,
        })
        .collect();
    let paging = one.paging(&asked);
    let links = found
        .into_iter()
        .zip(labels)
        .zip(paging)
        .map(|(((element, url, rel), label), paging)| WrittenLink {
            place: place_of(one.frame(Element::from(element))),
            url,
            label,
            rel,
            paging,
        })
        .collect();
    Written {
        links,
        next,
        previous,
    }
}

/// Where a link stands: the part of the page's frame the page side says it stands in, else the
/// page's content.
fn place_of(frame: Option<FramePart>) -> Place {
    match frame {
        None => Place::Content,
        Some(FramePart::Navigation) => Place::Navigation,
        Some(FramePart::Banner) => Place::Header,
        Some(FramePart::Footer) => Place::Footer,
        Some(FramePart::Sidebar) => Place::Aside,
    }
}

/// A link's label: its text, what the page shows.
fn label_of(page: &ParsedPage, link: ElementRef<'_>, one: &OnePage<'_>) -> String {
    // What the page shows of it, but what the page side says the page draws otherwise than its
    // markup says.
    let text = shown_text(page, link, usize::MAX, &mut |inner| {
        if one.drawn_otherwise(Element::from(inner)) {
            Take::Nothing
        } else {
            Take::Text
        }
    });
    if !text.is_empty() {
        return text;
    }
    let alt = elements(link)
        .skip(1)
        .filter(|inner| inner.value().name() == "img")
        .map(|image| image.attr("alt").unwrap_or("").trim())
        .find(|alt| !alt.is_empty())
        .unwrap_or("");
    [link.attr("aria-label"), Some(alt), link.attr("title")]
        .into_iter()
        .map(|name| collapsed([name.unwrap_or("")]))
        .find(|name| !name.is_empty())
        .unwrap_or_default()
}
