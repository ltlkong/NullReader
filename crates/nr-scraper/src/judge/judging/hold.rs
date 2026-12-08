//! Holding a document back while it is judged.

use bytes::Bytes;
use futures::{Stream, StreamExt};

use super::{Judgement, Judging, Look};
use crate::judge::inspect::Inspector;
use crate::judge::outcome::Unjudged;

/// The start of a document, held, and what it was judged.
#[derive(Debug)]
pub struct Held {
    /// The document's start, as it was read, chunk by chunk.
    pub chunks: Vec<Bytes>,
    /// The whole body is in `chunks`.
    pub ended: bool,
    /// What the document was judged (`None`: whole).
    pub judgement: Option<Judgement>,
}

impl Held {
    /// Bytes held.
    pub fn bytes(&self) -> usize {
        self.chunks.iter().map(Bytes::len).sum()
    }

    /// The whole body was read and is only white space.
    pub fn is_blank(&self) -> bool {
        self.ended
            && self
                .chunks
                .iter()
                .all(|c| c.iter().all(u8::is_ascii_whitespace))
    }
}

/// Read `body` from its start, inspecting it, until the judgement is settled, the body ends, or
/// `hold_bytes` were read and the inspector told how the document is read.
pub(crate) async fn hold<E: From<Unjudged>>(
    body: &mut (impl Stream<Item = Result<Bytes, E>> + Unpin),
    inspector: &mut Inspector,
    judge: &mut Judging,
    hold_bytes: usize,
) -> Result<Held, E> {
    let mut chunks = Vec::new();
    loop {
        if inspector.ended() || (inspector.seen() >= hold_bytes && inspector.sniffed().is_some()) {
            let judgement = judge.conclude(inspector, &chunks).await?;
            return Ok(Held {
                chunks,
                ended: inspector.whole(),
                judgement,
            });
        }
        if let Look::Settled(judgement) = judge.look(inspector)? {
            return Ok(Held {
                chunks,
                ended: false,
                judgement,
            });
        }
        let Some(chunk) = body.next().await else {
            inspector.end();
            let judgement = judge.conclude(inspector, &chunks).await?;
            return Ok(Held {
                chunks,
                ended: true,
                judgement,
            });
        };
        let chunk = chunk?;
        inspector.feed(&chunk);
        chunks.push(chunk);
    }
}
