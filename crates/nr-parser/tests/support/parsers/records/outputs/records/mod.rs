//! Pages for the records parser's tests, parsed as the parser reads them.

use html_markdown::ParsedPage;
use url::Url;

pub(crate) const PAGE_URL: &str = "https://example.com/dir/page";

/// `html` parsed at [`PAGE_URL`].
pub(crate) fn parse(html: &str) -> ParsedPage {
    crate::page::pages::parsed(html, &url())
}

pub(crate) fn url() -> Url {
    Url::parse(PAGE_URL).unwrap()
}
