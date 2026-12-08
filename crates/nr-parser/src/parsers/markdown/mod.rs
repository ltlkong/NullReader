//! The `markdown` parser: readable representations of a page, and the Markdown of a file that is
//! no page ([`file`]).
//!
//! * `markdown`: what the page shows, as Markdown (`doc_markdown`);
//! * `html`: the whole page as the one reading shows it ([`doc_markdown::shown_html`] of the
//!   page's one parse): what its markup and its own style hide left out, its frame and its notices
//!   kept, the frames read into it in their iframes' places, with no script, style, comment or event
//!   handler; written in UTF-8.

mod file;

use std::sync::LazyLock;

use async_trait::async_trait;
use doc_markdown::{DocumentKind, Links, Options, convert};
use nr_shared::model::{ContentKind, FormatSpec};

use crate::parsers::page::PAGE;
use crate::{Document, DocumentPage, Makes, OutputSink, Outputs, Pages, ParseError, Parser};

pub(crate) struct MarkdownParser;

/// Main content converted to Markdown.
pub(crate) const MARKDOWN: FormatSpec =
    FormatSpec::new("markdown", "md", "text/markdown; charset=utf-8", true);
/// The whole page as it shows, with no script, style, comment or event handler.
pub(crate) const HTML: FormatSpec =
    FormatSpec::new("html", "html", "text/html; charset=utf-8", true);

/// The kinds of file `markdown` is made of: a page; the documents `doc_markdown` reads (PDF, the
/// office, `OpenDocument`, RTF, EPUB and CSV files), by its own list; JSON; a text and a Markdown
/// file, written as they are.
static MARKDOWN_OF: LazyLock<Vec<ContentKind>> = LazyLock::new(|| {
    let documents = DocumentKind::ALL.map(DocumentKind::extension);
    std::iter::once("html")
        .chain(documents)
        .chain(["json", "text", "md"])
        .map(ContentKind::from_static)
        .collect()
});

static MAKES: LazyLock<[Makes; 2]> = LazyLock::new(|| {
    [
        Makes {
            format: MARKDOWN,
            of: &MARKDOWN_OF,
        },
        Makes {
            format: HTML,
            of: PAGE,
        },
    ]
});

#[async_trait]
impl Parser for MarkdownParser {
    fn makes(&self) -> &'static [Makes] {
        &*MAKES
    }

    /// The page goes to up to two independent consumers, each run on the page's thread
    /// ([`DocumentPage`]) on its one parse: its `markdown` and its `html`; a file that is no page
    /// makes its Markdown alone, of its bytes.
    async fn convert(
        &self,
        doc: Document,
        page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        // Each converter holds its own sink handle.
        let [markdown_sink, html_sink] = out.take([&MARKDOWN.format, &HTML.format]);
        let Some(page) = page else {
            return match markdown_sink {
                Some(sink) => file::run(doc, sink).await,
                None => Ok(()),
            };
        };

        tokio::try_join!(
            async {
                match markdown_sink {
                    Some(sink) => page_markdown(&page, doc.pages, sink).await,
                    None => Ok(()),
                }
            },
            async {
                match html_sink {
                    Some(sink) => page_html(&page, sink).await,
                    None => Ok(()),
                }
            },
        )?;
        Ok(())
    }
}

/// The page converted once, on its thread, its Markdown written to `sink`.
async fn page_markdown(
    page: &DocumentPage,
    pages: Pages,
    sink: OutputSink,
) -> Result<(), ParseError> {
    let markdown = page
        .read("markdown", move |page| {
            let (parsed, stop) = (page.parsed()?, page.stop());
            let leaving = pages.leaving_out(parsed.url());
            let told = || stop.told();
            let markdown = convert(
                parsed,
                &Options {
                    links: Links::Reference,
                    glance: true,
                    stop: Some(&told),
                    ..Options::default()
                },
                &mut leaving.page(parsed),
            )
            .map_err(|_stopped| ParseError::Canceled)?;
            stop.check()?;
            Ok(markdown)
        })
        .await?;
    sink.write(markdown).await
}

/// The page's `html`, made on the page's thread and written to `sink`.
async fn page_html(page: &DocumentPage, sink: OutputSink) -> Result<(), ParseError> {
    let html = page
        .read("markdown", |page| {
            let html = doc_markdown::shown_html(page.parsed()?);
            page.stop().check()?;
            Ok(html)
        })
        .await?;
    sink.write(html).await
}

#[cfg(test)]
#[path = "../../../tests/unit/parsers/markdown/mod.rs"]
mod tests;
