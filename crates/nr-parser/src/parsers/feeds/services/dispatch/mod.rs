//! The [`Parser`] implementation.

use crate::parsers::helpers::page_json;
use crate::{Document, DocumentPage, Outputs, ParseError, Parser};
use async_trait::async_trait;
use nr_shared::model::{ContentKind, FormatSpec};

use crate::parsers::feeds::outputs::feeds;

/// JSON: the feeds and sitemaps the page declares.
pub(crate) const FEEDS: FormatSpec = FormatSpec::new("feeds", "json", "application/json", true);

const OUTPUTS: &[FormatSpec] = &[FEEDS];

pub(crate) struct FeedsParser;

#[async_trait]
impl Parser for FeedsParser {
    fn name(&self) -> &'static str {
        "feeds"
    }

    fn accepts(&self) -> &'static [ContentKind] {
        crate::parsers::helpers::PAGE
    }

    fn outputs(&self) -> &'static [FormatSpec] {
        OUTPUTS
    }

    async fn convert(
        &self,
        _doc: Document,
        page: DocumentPage,
        out: Outputs,
    ) -> Result<(), ParseError> {
        page_json("feeds", &FEEDS, &page, out, |page, _stop| {
            Ok(feeds::of_page(page).to_json())
        })
        .await
    }
}
