//! What a page says of itself in its tags, as written, read over the whole document as a browser
//! reads it.

use doc_markdown::ParsedPage;
use doc_markdown::address::web_address;
use url::Url;

use page_reading::{elements, is_declared_link, is_html_named};

/// An icon the page names: its address, the `rel` token that names it, its declared sizes and type,
/// a mask icon's `color`, each as written.
#[derive(Debug)]
pub(super) struct Icon {
    pub url: Url,
    pub rel: String,
    pub sizes: Option<String>,
    pub kind: Option<String>,
    pub color: Option<String>,
}

/// What the page says of itself, each meta tag's values in page order.
#[derive(Debug)]
pub(super) struct Head {
    /// The address the page's addresses are resolved against; none for a page with no address that
    /// names no base whole.
    pub base: Option<Url>,
    /// Its title and meta tags, as the parse reads them.
    said: doc_markdown::Head,
    /// Every `<link>` the page declares whose `rel` names an icon (any token holding `icon`).
    pub icons: Vec<Icon>,
}

impl Head {
    /// What `page` says of itself.
    pub(super) fn read(page: &ParsedPage) -> Self {
        let mut head = Self {
            base: page.base().cloned(),
            said: page.head(),
            icons: Vec::new(),
        };
        for element in elements(page.html().root_element()) {
            if is_html_named(element, "link") && is_declared_link(page, element) {
                head.file_icon(element.value());
            }
        }
        head
    }

    /// The first HTML `<title>`'s text, white space collapsed.
    pub(super) fn title(&self) -> Option<&str> {
        self.said.title()
    }

    /// The values of the Open Graph property `name`.
    pub(super) fn open_graph<'a>(&'a self, name: &'a str) -> Vec<&'a str> {
        self.said.open_graph(name).collect()
    }

    /// The values of the meta tag `name` (lower case).
    pub(super) fn meta<'a>(&'a self, name: &'a str) -> Vec<&'a str> {
        self.said.meta(name).collect()
    }

    /// The page's description: its first `<meta name="description">`.
    pub(super) fn description(&self) -> Option<&str> {
        self.said.meta("description").next()
    }

    /// Files a `<link>` that names an icon.
    fn file_icon(&mut self, element: &scraper::node::Element) {
        let rel = element.attr("rel").unwrap_or("").to_lowercase();
        let Some(named) = rel.split_whitespace().find(|token| token.contains("icon")) else {
            return;
        };
        let Some(url) = web_address(element.attr("href").unwrap_or(""), self.base.as_ref()) else {
            return;
        };
        let written = |name: &str| element.attr(name).map(str::to_string);
        self.icons.push(Icon {
            url,
            rel: named.to_string(),
            sizes: written("sizes"),
            kind: written("type"),
            color: written("color"),
        });
    }
}
