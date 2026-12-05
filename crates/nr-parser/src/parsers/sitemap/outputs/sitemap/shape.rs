//! The `sitemap` output's shape (JSON).

use std::rc::Rc;

use serde::{Serialize, Serializer};

/// The `sitemap` output.
#[derive(Debug, Default, Serialize)]
pub(crate) struct SitemapPart {
    /// The sitemap files a sitemap index names, or a site's robots.txt by its `Sitemap:` lines.
    #[serde(serialize_with = "addresses")]
    pub sitemaps: Vec<Rc<str>>,
    /// The addresses a sitemap lists; none for a sitemap index or a robots.txt.
    #[serde(serialize_with = "addresses")]
    pub urls: Vec<Rc<str>>,
    /// A robots.txt's text as read: its first 500 KiB, cut at a line's end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub robots: Option<String>,
}

impl SitemapPart {
    pub(crate) fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("the sitemap output is JSON")
    }
}

/// A list of addresses, as a list of strings.
fn addresses<S: Serializer>(list: &[Rc<str>], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(list.iter().map(|address| &**address))
}
