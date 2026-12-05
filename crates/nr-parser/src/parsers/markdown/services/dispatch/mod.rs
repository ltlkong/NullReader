//! Routes one incoming document to the converters of the requested outputs.

use crate::{Document, DocumentPage, Outputs, ParseError, Parser};
use async_trait::async_trait;
use nr_shared::model::{ContentKind, FormatSpec};

use crate::parsers::markdown::outputs::markdown;
use crate::parsers::markdown::services::rewrite;

pub(crate) struct MarkdownParser;

/// Main content converted to Markdown.
pub(crate) const MARKDOWN: FormatSpec =
    FormatSpec::new("markdown", "md", "text/markdown; charset=utf-8", true);
/// Visible text only.
pub(crate) const TEXT: FormatSpec =
    FormatSpec::new("text", "txt", "text/plain; charset=utf-8", true);
/// HTML with scripts, styles and other non-content noise stripped.
pub(crate) const HTML: FormatSpec =
    FormatSpec::new("html", "html", "text/html; charset=utf-8", true);

const OUTPUTS: &[FormatSpec] = &[MARKDOWN, TEXT, HTML];

#[async_trait]
impl Parser for MarkdownParser {
    fn name(&self) -> &'static str {
        "markdown"
    }

    fn accepts(&self) -> &'static [ContentKind] {
        crate::parsers::helpers::PAGE
    }

    fn outputs(&self) -> &'static [FormatSpec] {
        OUTPUTS
    }

    /// The page goes to up to two independent consumers, each run on the page's thread
    /// ([`DocumentPage`]).
    async fn convert(
        &self,
        doc: Document,
        page: DocumentPage,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let markdown_sink = out.get(&MARKDOWN.format);
        let rewrite_sinks = rewrite::Sinks {
            text: out.get(&TEXT.format),
            html: out.get(&HTML.format),
        };
        // Each converter holds its own sink handle.
        drop(out);

        tokio::try_join!(
            async {
                match markdown_sink {
                    Some(sink) => markdown::run(&page, doc.pages, sink).await,
                    None => Ok(()),
                }
            },
            async {
                if rewrite_sinks.any() {
                    rewrite::run(&page, rewrite_sinks).await
                } else {
                    Ok(())
                }
            },
        )?;
        Ok(())
    }
}
