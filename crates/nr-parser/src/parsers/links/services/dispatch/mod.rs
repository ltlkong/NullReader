//! The [`Parser`] implementation.

use crate::parsers::helpers::page_json;
use crate::{Document, DocumentPage, Outputs, ParseError, Parser};
use async_trait::async_trait;
use nr_shared::model::{ContentKind, FormatSpec};

use crate::parsers::links::outputs::links;

/// JSON: every page the page links to, once, with where its links stand, and the next and previous
/// page.
pub(crate) const LINKS: FormatSpec = FormatSpec::new("links", "json", "application/json", true);

const OUTPUTS: &[FormatSpec] = &[LINKS];

pub(crate) struct LinksParser;

#[async_trait]
impl Parser for LinksParser {
    fn name(&self) -> &'static str {
        "links"
    }

    fn accepts(&self) -> &'static [ContentKind] {
        crate::parsers::helpers::PAGE
    }

    fn outputs(&self) -> &'static [FormatSpec] {
        OUTPUTS
    }

    async fn convert(
        &self,
        doc: Document,
        page: DocumentPage,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let pages = doc.pages;
        page_json("links", &LINKS, &page, out, move |page, _stop| {
            Ok(links::of_page(page, &mut pages.reading(page)).to_json())
        })
        .await
    }
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/links/services/dispatch/mod.rs"]
mod tests;
