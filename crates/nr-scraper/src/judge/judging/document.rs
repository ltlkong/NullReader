//! The document as read, for the layers that read it itself.

use std::borrow::Cow;
use std::sync::OnceLock;

use bytes::Bytes;
use html_encoding::Sniffed;

pub(crate) struct Document {
    chunks: Vec<Bytes>,
    /// How much of the chunks is the document read: what the inspection read before it stopped.
    len: usize,
    /// What is read is all of the chunks: nothing of them is past where the inspection stopped.
    whole: bool,
    joined: OnceLock<Vec<u8>>,
    /// How it is read.
    sniffed: Sniffed,
    /// The text of a document in another encoding than UTF-8.
    decoded: OnceLock<String>,
}

impl Document {
    /// The first `len` bytes of `chunks`, read as `sniffed` says.
    pub(crate) fn new(chunks: &[Bytes], len: usize, sniffed: Sniffed) -> Self {
        let all = chunks.iter().map(Bytes::len).sum();
        let len = len.min(all);
        Self {
            chunks: chunks.to_vec(),
            len,
            whole: len == all,
            joined: OnceLock::new(),
            sniffed,
            decoded: OnceLock::new(),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Whether what is read is all of the chunks, none of them past where the inspection stopped.
    pub(crate) fn whole(&self) -> bool {
        self.whole
    }

    /// Its text as UTF-8: a UTF-8 document's own bytes, another's decoded; the byte order mark left
    /// out.
    pub(crate) fn utf8(&self) -> &[u8] {
        if self.sniffed.is_utf8() {
            self.bytes().get(self.sniffed.bom()..).unwrap_or_default()
        } else {
            self.decoded().as_bytes()
        }
    }

    /// Its text, a malformed sequence read as U+FFFD.
    pub(crate) fn text(&self) -> Cow<'_, str> {
        if self.sniffed.is_utf8() {
            self.sniffed.decode(self.bytes())
        } else {
            Cow::Borrowed(self.decoded())
        }
    }

    fn decoded(&self) -> &str {
        self.decoded
            .get_or_init(|| self.sniffed.decode(self.bytes()).into_owned())
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        match self.chunks.as_slice() {
            [] => &[],
            [one] => &one[..self.len],
            chunks => self.joined.get_or_init(|| {
                let mut joined = Vec::with_capacity(self.len);
                for chunk in chunks {
                    let room = self.len - joined.len();
                    joined.extend_from_slice(&chunk[..chunk.len().min(room)]);
                }
                joined
            }),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/judging/document.rs"]
mod tests;
