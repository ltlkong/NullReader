//! The judged document, whole.

use crate::judge::Held;
use bytes::{Bytes, BytesMut};
use futures::StreamExt;

use crate::interfaces::ScrapeError;
use crate::interfaces::tool::BodyStream;

/// The document `held` began, with the rest of `body` after it unless the held part ended it.
pub(crate) async fn read(held: Held, mut body: BodyStream) -> Result<Bytes, ScrapeError> {
    let mut chunks = held.chunks;
    if !held.ended {
        while let Some(chunk) = body.next().await {
            chunks.push(chunk?);
        }
    }
    Ok(join(chunks))
}

/// Chunks as one buffer: the chunk itself when there is one, else one copy into a buffer of the
/// exact size, each chunk let go once copied.
fn join(mut chunks: Vec<Bytes>) -> Bytes {
    if chunks.len() <= 1 {
        return chunks.pop().unwrap_or_default();
    }
    let mut whole = BytesMut::with_capacity(chunks.iter().map(Bytes::len).sum());
    for chunk in chunks {
        whole.extend_from_slice(&chunk);
    }
    whole.freeze()
}

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/document/whole.rs"]
mod tests;
