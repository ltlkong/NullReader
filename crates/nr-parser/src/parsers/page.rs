//! What the parsers that read a page take, and the one way each of them that writes one JSON format
//! converts.

use nr_shared::model::{ContentKind, FormatSpec};

use crate::{DocumentPage, Outputs, PageRead, ParseError};

/// What the parsers that read a page accept: a step's file that is a page, its HTML.
pub(crate) const PAGE: &[ContentKind] = &[ContentKind::from_static("html")];

/// The page a parser that reads one is given, every kind it reads being a page's ([`PAGE`]).
///
/// # Errors
/// [`ParseError::Convert`] for a file that is no page, which such a parser is never given.
pub(crate) fn page_of(page: Option<DocumentPage>) -> Result<DocumentPage, ParseError> {
    page.ok_or_else(|| ParseError::convert("the file is no page"))
}

/// The convert of a parser `name` that writes one JSON format, `spec`, of the page: `read` run on
/// the page's thread, when the task asked that format.
pub(crate) async fn page_json<F>(
    name: &'static str,
    spec: &FormatSpec,
    page: &DocumentPage,
    out: Outputs,
    read: F,
) -> Result<(), ParseError>
where
    F: FnOnce(&PageRead<'_>) -> Result<Vec<u8>, ParseError> + Send + 'static,
{
    let [Some(sink)] = out.take([&spec.format]) else {
        return Ok(());
    };
    let json = page
        .read(name, move |page| {
            let json = read(page)?;
            page.stop().check()?;
            Ok(json)
        })
        .await?;
    sink.write(json).await
}
