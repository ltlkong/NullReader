//! The `links` output's shape (JSON).

use serde::Serialize;

/// The `links` output.
#[derive(Debug, Serialize)]
pub(crate) struct LinksPart {
    pub links: Vec<Link>,
    /// The next page's address: the head's `<link rel=next>`, else the first link to the next page.
    pub next: Option<String>,
    /// The previous page, as `next`.
    pub previous: Option<String>,
}

/// A page the page links to, once.
#[derive(Debug, Serialize)]
pub(crate) struct Link {
    /// The address of the page its links lead to, absolute, `http:` or `https:`, without a fragment
    /// that names a place on the page and with one that is a hash route.
    pub url: String,
    /// Its label: the first of its links' labels that is not empty, each a link's text, else its
    /// `aria-label`, the `alt` of an image in it or its `title`.
    pub text: String,
    /// Its links' `rel` tokens, lower case, each once.
    pub rel: Vec<String>,
    /// Whether it leads to the page's own site, as a browser tells sites apart.
    pub site: Site,
    /// Where its links stand, each place once, in the order they first stand there, by the page's
    /// own marking.
    pub places: Vec<Place>,
    /// The page it is when it is the next or previous page.
    pub paging: Option<Paging>,
}

/// Whether a link leads to the page's own site.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Site {
    Internal,
    External,
}

/// Where a link stands on the page.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Place {
    /// The page's content.
    Content,
    /// Its navigation.
    Navigation,
    /// Its banner.
    Header,
    /// Its footer.
    Footer,
    /// A sidebar of links.
    Aside,
}

/// The page a link leads to beside the page it is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Paging {
    Next,
    Previous,
}

impl LinksPart {
    pub(crate) fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("the links output is JSON")
    }
}
