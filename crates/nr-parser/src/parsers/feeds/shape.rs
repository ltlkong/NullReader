//! The `feeds` output's shape (JSON).

use serde::Serialize;

/// The `feeds` output.
#[derive(Debug, Default, Serialize)]
pub(crate) struct FeedsPart {
    /// Each `<link rel="alternate">` with a feed's type (RSS, Atom, JSON Feed, RDF).
    pub feeds: Vec<Feed>,
    /// Each `<link rel="sitemap">`.
    pub sitemaps: Vec<Sitemap>,
}

/// A feed the page declares.
#[derive(Debug, Serialize)]
pub(crate) struct Feed {
    /// Its address, absolute, `http:` or `https:`.
    pub url: String,
    pub format: FeedFormat,
    /// Its `title`, trimmed; none for none or an empty one.
    pub title: Option<String>,
}

/// A feed's format, by the type it is declared with.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FeedFormat {
    /// RSS 2.0.
    Rss,
    Atom,
    /// JSON Feed.
    Json,
    /// RSS 1.0.
    Rdf,
}

/// A sitemap the page declares.
#[derive(Debug, Serialize)]
pub(crate) struct Sitemap {
    /// Its address, absolute, `http:` or `https:`.
    pub url: String,
    /// Its `type` as written, trimmed; none for none or an empty one.
    pub r#type: Option<String>,
}

impl FeedsPart {
    pub(crate) fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("the feeds output is JSON")
    }
}
