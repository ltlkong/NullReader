//! The [`Parser`] implementation.

use crate::{Document, DocumentPage, OutputSink, Outputs, ParseError, Parser};
use async_trait::async_trait;
use nr_shared::model::{ContentKind, FormatSpec};

use crate::parsers::sitemap::outputs::sitemap;

/// The kinds of file it reads, the reply as it came, its body with its content encoding undone.
const INPUT: &[ContentKind] = &[
    ContentKind::from_static("xml"),
    ContentKind::from_static("text"),
    ContentKind::from_static("other"),
    ContentKind::from_static("html"),
];

/// JSON: the sitemap files a robots.txt or a sitemap index names, the addresses a sitemap lists.
pub(crate) const SITEMAP: FormatSpec = FormatSpec::new("sitemap", "json", "application/json", true);

const OUTPUTS: &[FormatSpec] = &[SITEMAP];

pub(crate) struct SitemapParser;

#[async_trait]
impl Parser for SitemapParser {
    fn name(&self) -> &'static str {
        "sitemap"
    }

    fn accepts(&self) -> &'static [ContentKind] {
        INPUT
    }

    fn outputs(&self) -> &'static [FormatSpec] {
        OUTPUTS
    }

    /// A sitemap is read as a file, as it streams: no page of it.
    async fn convert(
        &self,
        doc: Document,
        _page: DocumentPage,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let sink = out.get(&SITEMAP.format);
        // Keep the output open only through the handle that writes it.
        drop(out);
        match sink {
            Some(sink) => run(doc, sink).await,
            None => Ok(()),
        }
    }
}

/// What the file names, as JSON, written to `sink`.
pub(crate) async fn run(doc: Document, sink: OutputSink) -> Result<(), ParseError> {
    let Document {
        url, body, stop, ..
    } = doc;
    let json = tokio::task::spawn_blocking(move || {
        stop.check()?;
        let part = sitemap::of_file(&body, &url, &stop)?;
        stop.check()?;
        Ok(part.to_json())
    })
    .await
    .map_err(|join| ParseError::Convert(format!("sitemap: {join}")))??;
    sink.write(json).await
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/sitemap/services/dispatch/mod.rs"]
mod tests;
