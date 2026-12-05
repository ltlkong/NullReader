//! Pages for the package's tests, parsed as every caller parses them ([`ParsedPage::parse`]).

use html_markdown::{ParseOptions, ParsedPage};
use url::Url;

pub(crate) const PAGE_URL: &str = "https://example.com/dir/page";

/// `html` parsed at [`PAGE_URL`].
pub(crate) fn parse(html: &str) -> ParsedPage {
    ParsedPage::parse(html, &url(), &ParseOptions::default()).unwrap()
}

pub(crate) fn url() -> Url {
    Url::parse(PAGE_URL).unwrap()
}
