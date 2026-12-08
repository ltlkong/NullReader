//! `markdown` of a file that is no page, of its bytes: a document `doc_markdown` reads, written by
//! its one writer; a JSON file, by its shape; a text or Markdown file, as it is. A file of text (a
//! text, Markdown, JSON or CSV file) is read by its byte order mark, else the charset its reply
//! named, else as UTF-8, never by a `<meta>` it holds: it is no page. Converted on a
//! blocking thread, as a page is read on its own: a document's reading cannot be told to stop, so
//! the stop is asked before it and after.

use doc_markdown::{
    DocumentError, DocumentKind, JsonError, Links, Writing, convert_document, convert_json,
};

use crate::interfaces::blocking;
use crate::{Document, OutputSink, ParseError, Stop};

/// The kinds of file written as they are.
const AS_THEY_ARE: [&str; 2] = ["text", "md"];

/// The kind of file read as JSON.
const JSON: &str = "json";

/// The Markdown of `doc`'s file, written to `sink`.
pub(crate) async fn run(doc: Document, sink: OutputSink) -> Result<(), ParseError> {
    let Document {
        url,
        kind,
        charset,
        body,
        stop,
        ..
    } = doc;
    let markdown = blocking("markdown", stop, move |stop| {
        of_file(&body, kind.as_str(), charset.as_deref(), url.as_ref(), stop)
    })
    .await?;
    sink.write(markdown).await
}

/// The Markdown of a file of the kind `kind`, at `url` (none for a file uploaded).
fn of_file(
    body: &[u8],
    kind: &str,
    charset: Option<&str>,
    url: Option<&url::Url>,
    stop: &Stop,
) -> Result<String, ParseError> {
    if AS_THEY_ARE.contains(&kind) {
        return Ok(html_encoding::decode_text(body, charset).into_owned());
    }
    let told = || stop.told();
    let writing = Writing {
        links: Links::Reference,
        glance: true,
        stop: Some(&told),
    };
    if kind == JSON {
        let text = html_encoding::decode_text(body, charset);
        return convert_json(&text, url, &writing).map_err(|error| match error {
            JsonError::Stopped => ParseError::Canceled,
            JsonError::Unread(_) => ParseError::Convert(Box::new(error)),
        });
    }
    let Some(document) = DocumentKind::of_extension(kind) else {
        return Err(ParseError::convert(format!(
            "no Markdown is made of a file of the kind {kind}"
        )));
    };
    // A CSV is text: read by its charset here, handed on as UTF-8.
    let text;
    let bytes = if document == DocumentKind::Csv {
        text = html_encoding::decode_text(body, charset);
        text.as_bytes()
    } else {
        body
    };
    convert_document(bytes, document, url, &writing).map_err(|error| match error {
        DocumentError::Stopped => ParseError::Canceled,
        DocumentError::TooLarge(_) => ParseError::TooLarge(Box::new(error)),
        DocumentError::Unread(_) => ParseError::Convert(Box::new(error)),
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/parsers/markdown/file.rs"]
mod tests;
