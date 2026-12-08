//! What a step's reply is: the one table of content kinds ([`nr_shared::content`]), told of a reply
//! as it streams.

use futures::StreamExt;
use http::HeaderMap;

pub use nr_shared::content::{
    CONTENT, Content, Kind, SNIFFED_BYTES, Shown, charset, content_type, kinds, mime_of,
};

use crate::interfaces::ScrapeError;
use crate::interfaces::tool::BodyStream;

/// What a reply with `headers` and `body` is ([`Content::of`]), and its body whole as it came.
///
/// # Errors
/// The body's own failure while its first bytes are read.
pub async fn of_reply(
    headers: &HeaderMap,
    mut body: BodyStream,
) -> Result<(Content, BodyStream), ScrapeError> {
    let header = content_type(headers);
    if let Some(content) = Content::named(header) {
        return Ok((content, body));
    }
    let mut read = Vec::new();
    let mut len = 0;
    while len < SNIFFED_BYTES {
        let Some(chunk) = body.next().await else {
            break;
        };
        let chunk = chunk?;
        len += chunk.len();
        read.push(chunk);
    }
    let mut first = Vec::with_capacity(len.min(SNIFFED_BYTES));
    for chunk in &read {
        let room = SNIFFED_BYTES - first.len();
        first.extend_from_slice(&chunk[..chunk.len().min(room)]);
    }
    let content = Content::of(header, &first);
    let body = futures::stream::iter(read.into_iter().map(Ok))
        .chain(body)
        .boxed();
    Ok((content, body))
}

#[cfg(test)]
#[path = "../../tests/unit/content/mod.rs"]
mod tests;
