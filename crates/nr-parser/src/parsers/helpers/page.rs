//! What the parsers that read a page take, and the one way each of them that writes one JSON format
//! converts.

use html_markdown::ParsedPage;
use nr_shared::model::{ContentKind, FormatSpec};

use crate::{DocumentPage, Outputs, ParseError, Stop};

/// What the parsers that read a page accept: a step's file that is a page, its HTML.
pub(crate) const PAGE: &[ContentKind] = &[ContentKind::from_static("html")];

/// The convert of a parser `name` that writes one JSON format, `spec`, of the page.
pub(crate) async fn page_json<F>(
    name: &'static str,
    spec: &FormatSpec,
    page: &DocumentPage,
    out: Outputs,
    read: F,
) -> Result<(), ParseError>
where
    F: FnOnce(&ParsedPage, &Stop) -> Result<Vec<u8>, ParseError> + Send + 'static,
{
    let sink = out.get(&spec.format);
    // Keep the output open only through the handle that writes it.
    drop(out);
    let Some(sink) = sink else {
        return Ok(());
    };
    let json = page
        .read(name, move |page| {
            let stop = page.stop().clone();
            let parsed = page.parsed()?;
            stop.check()?;
            let json = read(parsed, &stop)?;
            stop.check()?;
            Ok(json)
        })
        .await?;
    sink.write(json).await
}
