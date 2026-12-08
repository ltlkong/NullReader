//! Pages for the records parser's tests, parsed as the parser reads them.

use doc_markdown::ParsedPage;
use url::Url;

use crate::page::RecordsSeed;

pub(crate) const PAGE_URL: &str = "https://example.com/dir/page";

/// `html` parsed at [`PAGE_URL`].
pub(crate) fn parse(html: &str) -> ParsedPage {
    crate::page::pages::parsed(html, &url())
}

pub(crate) fn url() -> Url {
    Url::parse(PAGE_URL).unwrap()
}

/// What the records parser reads by, of the parsers' base seed.
pub(crate) fn seed() -> RecordsSeed {
    crate::page::pages::parts().records().clone()
}
