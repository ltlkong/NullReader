//! The [`Parser`] implementation.

use crate::{Document, DocumentPage, OutputSink, Outputs, ParseError, Parser};
use async_trait::async_trait;
use nr_shared::model::{ContentKind, FormatSpec};
use page_reading::Dom;

use crate::parsers::records::outputs::records;

/// JSON: the page's repeated items read as lists of records with named fields.
pub(crate) const RECORDS: FormatSpec = FormatSpec::new("records", "json", "application/json", true);

const OUTPUTS: &[FormatSpec] = &[RECORDS];

pub(crate) struct RecordsParser;

/// Sinks of the requested outputs.
pub(crate) struct Sinks {
    pub records: Option<OutputSink>,
}

#[async_trait]
impl Parser for RecordsParser {
    fn name(&self) -> &'static str {
        "records"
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
        let sinks = Sinks {
            records: out.get(&RECORDS.format),
        };
        // Keep each output open only through the handle that writes it.
        drop(out);
        run(doc, &page, sinks).await
    }
}

/// The records of `doc`'s page, read on its thread, with what the page side leaves out of it,
/// written to their sink.
pub(crate) async fn run(
    doc: Document,
    page: &DocumentPage,
    sinks: Sinks,
) -> Result<(), ParseError> {
    let Some(records_sink) = sinks.records else {
        return Ok(());
    };
    let url = doc.url.clone();
    let pages = doc.pages;
    let (json, lists) = page
        .read("records", move |page| {
            let stop = page.stop().clone();
            let parsed = page.parsed()?;
            stop.check()?;
            let leaving = pages.leaving_out(parsed.url());
            let dom = Dom::build(parsed);
            stop.check()?;
            let doc = records::build(&dom, &leaving, &stop)?;
            Ok((doc.to_json(), doc.lists.len()))
        })
        .await?;
    tracing::debug!(%url, lists, bytes = json.len(), "records extracted");
    records_sink.write(json).await
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/records/services/dispatch/mod.rs"]
mod tests;
