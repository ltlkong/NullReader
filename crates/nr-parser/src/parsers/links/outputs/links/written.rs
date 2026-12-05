//! A page's links as its HTML writes them.

use crate::{FramePart, PageLink, PageReading, Paging};
use html_markdown::address::web_address;
use html_markdown::{Element, ParsedPage};
use scraper::{ElementRef, Node};
use url::Url;

use super::shape::Place;
use page_reading::{collapsed, elements, is_html, is_html_named, rel_of};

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

/// The links `page` writes; `reading` is the page side's reading of the page.
pub(super) fn written(page: &ParsedPage, reading: &mut PageReading<'_>) -> Written {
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
            "link" if declared(page, element) => {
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
        .map(|(element, ..)| label_of(page, *element, reading))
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
    let paging = reading.paging(&asked);
    let links = found
        .into_iter()
        .zip(labels)
        .zip(paging)
        .map(|(((element, url, rel), label), paging)| WrittenLink {
            place: place_of(reading.frame(Element::from(element))),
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

/// Whether the page declares `link`: it stands in its head, or in what it shows of its body.
fn declared(page: &ParsedPage, link: ElementRef<'_>) -> bool {
    link.parent()
        .and_then(ElementRef::wrap)
        .is_some_and(|parent| is_html_named(parent, "head") || page.shows(Element::from(parent)))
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
fn label_of(page: &ParsedPage, link: ElementRef<'_>, reading: &PageReading<'_>) -> String {
    let text = collapsed(texts(page, link, reading));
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

/// The texts under an element as written, but those of what the page does not show and of what the
/// page side says the page draws otherwise than its markup says.
fn texts<'a>(
    page: &ParsedPage,
    element: ElementRef<'a>,
    reading: &PageReading<'_>,
) -> Vec<&'a str> {
    let mut texts = Vec::new();
    let mut left: Vec<_> = element.children().rev().collect();
    while let Some(node) = left.pop() {
        match node.value() {
            Node::Text(text) => texts.push(&**text),
            Node::Element(_)
                if ElementRef::wrap(node).is_some_and(|inner| {
                    let inner = Element::from(inner);
                    page.shows(inner) && !reading.drawn_otherwise(inner)
                }) =>
            {
                left.extend(node.children().rev());
            }
            _ => {}
        }
    }
    texts
}
