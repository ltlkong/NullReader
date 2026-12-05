//! The page's glance (`Options::glance`).

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;
use url::Url;

use super::yaml;
use crate::read::Head;

/// The most headings of one level the glance lists as sections: an outline to decide by.
const MOST_SECTIONS: usize = 20;

/// What the glance counts of a block written.
#[derive(Debug)]
pub(crate) struct Counted {
    /// Where it starts in what is written.
    pub(crate) at: usize,
    /// How many words its text holds.
    pub(crate) words: usize,
    /// Its level and title, when it is a first or second level heading outside every quote and
    /// list.
    pub(crate) heading: Option<(u8, String)>,
}

/// How many words a text holds, as Unicode's word boundaries part them (UAX #29).
pub(crate) fn words_of(text: &str) -> usize {
    text.unicode_words().count()
}

/// `markdown` with the page's glance before it.
pub(crate) fn with_glance(
    markdown: String,
    head: &Head,
    url: &Url,
    counted: &[Counted],
    kept: Range<usize>,
    links: usize,
) -> String {
    let counted: Vec<&Counted> = counted
        .iter()
        .filter(|block| kept.contains(&block.at))
        .collect();
    let headings: Vec<(u8, &str)> = counted
        .iter()
        .filter_map(|block| block.heading.as_ref())
        .map(|(level, title)| (*level, title.as_str()))
        .collect();
    let outlines =
        |level: u8| headings.iter().filter(|heading| heading.0 == level).count() <= MOST_SECTIONS;
    let sections: Vec<&str> = headings
        .iter()
        .filter(|(level, _)| outlines(*level))
        .map(|(_, title)| *title)
        .collect();
    let canonical = head
        .canonical
        .as_deref()
        .filter(|canonical| *canonical != url.as_str());
    let named = [
        ("title", head.first(&["og:title"]).or(head.title.as_deref())),
        (
            "description",
            head.first(&["og:description", "description", "twitter:description"]),
        ),
        ("url", Some(url.as_str())),
        ("canonical", canonical),
        ("site", head.first(&["og:site_name", "application-name"])),
        ("type", head.first(&["og:type"])),
        ("language", head.language.as_deref()),
        ("author", head.first(&["author", "article:author"])),
        ("published", head.first(&["article:published_time", "date"])),
        (
            "modified",
            head.first(&["article:modified_time", "og:updated_time", "last-modified"]),
        ),
    ];
    let mut out = String::with_capacity(markdown.len() + 1024);
    out.push_str("---\n");
    for (key, value) in named {
        if let Some(value) = value {
            yaml::string(&mut out, key, value);
        }
    }
    yaml::count(
        &mut out,
        "words",
        counted.iter().map(|block| block.words).sum(),
    );
    if !sections.is_empty() {
        yaml::strings(&mut out, "sections", &sections);
    }
    if links > 0 {
        yaml::count(&mut out, "links", links);
    }
    out.push_str("\n---");
    if !markdown.is_empty() {
        out.push_str("\n\n");
        out.push_str(&markdown);
    }
    out
}

#[cfg(test)]
#[path = "../../tests/unit/write/glance.rs"]
mod tests;
