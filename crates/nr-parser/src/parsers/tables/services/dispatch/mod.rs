//! The [`Parser`] implementation.

use crate::parsers::helpers::page_json;
use crate::{Document, DocumentPage, Outputs, ParseError, Parser};
use async_trait::async_trait;
use nr_shared::model::{ContentKind, FormatSpec};

use crate::parsers::tables::outputs::tables;

/// JSON: every data table the page shows, as rows of cells on its grid.
pub(crate) const TABLES: FormatSpec = FormatSpec::new("tables", "json", "application/json", true);

const OUTPUTS: &[FormatSpec] = &[TABLES];

pub(crate) struct TablesParser;

#[async_trait]
impl Parser for TablesParser {
    fn name(&self) -> &'static str {
        "tables"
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
        page_json("tables", &TABLES, &page, out, move |page, _stop| {
            Ok(tables::of_page(page, &pages.leaving_out(page.url())).to_json())
        })
        .await
    }
}
