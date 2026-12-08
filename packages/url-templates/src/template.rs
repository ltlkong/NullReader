//! A template: a page's by itself, and two templates of alike pages merged.

use doc_markdown::ParsedPage;

use crate::shape::{AddressShape, text_of};

/// Two templates merge when their fingerprints are this alike (Jaccard).
pub const SIMILARITY: f64 = 0.5;

/// The addresses of alike pages and the structure of the pages filed into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// Its path's segments: each the text all its pages have there, or `None` for a wildcard.
    pub segments: Vec<Option<String>>,
    /// Its query's parameter names, sorted, each once; their values are wildcards.
    pub names: Vec<String>,
    /// The tag paths of its newest page, sorted, each once (`page_reading::tag_paths`).
    pub fingerprint: Vec<u32>,
    /// How many pages were filed into it.
    pub pages: u64,
}

impl Template {
    /// Its text: its wildcards named in order (`/r/{a}/comments/{b}/{c}/`, `/s?k={a}`).
    pub fn text(&self) -> String {
        text_of(&self.segments, &self.names)
    }

    /// How many of its segments are fixed.
    pub fn fixed(&self) -> usize {
        self.segments
            .iter()
            .filter(|segment| segment.is_some())
            .count()
    }

    /// Whether it holds a wildcard segment: it was merged of pages at addresses that differ in
    /// their path.
    pub fn has_wildcard(&self) -> bool {
        self.segments.iter().any(Option::is_none)
    }
}

/// The template of `page` by itself; none for a page that has no address.
pub fn of_page(page: &ParsedPage) -> Option<Template> {
    let shape = AddressShape::of(page.url()?);
    Some(Template {
        segments: shape.segments.into_iter().map(Some).collect(),
        names: shape.names,
        fingerprint: page_reading::tag_paths(page),
        pages: 1,
    })
}

/// `older` and `newer` merged, when their shapes are the same and their fingerprints are
/// [`SIMILARITY`] alike or more.
pub fn merge(older: &Template, newer: &Template) -> Option<Template> {
    let same_shape = older.segments.len() == newer.segments.len() && older.names == newer.names;
    if !same_shape || similarity(&older.fingerprint, &newer.fingerprint) < SIMILARITY {
        return None;
    }
    let segments = older
        .segments
        .iter()
        .zip(&newer.segments)
        .map(|(one, other)| one.clone().filter(|_| one == other))
        .collect();
    Some(Template {
        segments,
        names: newer.names.clone(),
        fingerprint: newer.fingerprint.clone(),
        pages: older.pages + newer.pages,
    })
}

/// How alike two fingerprints are, each sorted and each once.
pub fn similarity(one: &[u32], other: &[u32]) -> f64 {
    let (mut i, mut j, mut both) = (0, 0, 0usize);
    while i < one.len() && j < other.len() {
        match one[i].cmp(&other[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                both += 1;
                i += 1;
                j += 1;
            }
        }
    }
    let all = one.len() + other.len() - both;
    if all == 0 {
        1.0
    } else {
        both as f64 / all as f64
    }
}
