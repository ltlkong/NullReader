//! A sitemap file's bytes as its site meant them, read as a stream.

use std::io::{self, BufRead, BufReader, Read};
use std::sync::Arc;

use flate2::read::MultiGzDecoder;

use crate::ParseError;

/// The most bytes of a sitemap file, as it came and decompressed: the protocol's own bound.
const MOST_BYTES: u64 = 52_428_800;

/// The two bytes every gzip file starts with (RFC 1952).
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// UTF-8's byte order mark.
const BOM: &[u8] = b"\xEF\xBB\xBF";

/// More than [`MOST_BYTES`] came out of a compressed file.
#[derive(Debug, thiserror::Error)]
#[error(
    "the compressed sitemap holds, decompressed, more than the sitemap protocol's 52428800 bytes"
)]
struct Decompressed;

/// The bytes of `body`, a sitemap file as it came.
///
/// # Errors
/// [`ParseError::TooLarge`] for a file that came uncompressed in more than [`MOST_BYTES`].
pub(super) fn bytes(body: &[u8]) -> Result<Box<dyn BufRead + '_>, ParseError> {
    let mut plain: Box<dyn BufRead + '_> = if body.starts_with(&GZIP_MAGIC) {
        Box::new(BufReader::new(Capped {
            inner: MultiGzDecoder::new(body),
            left: MOST_BYTES,
        }))
    } else if body.len() as u64 > MOST_BYTES {
        return Err(ParseError::TooLarge(
            format!(
                "the sitemap is {} bytes, more than the sitemap protocol's {MOST_BYTES} bytes",
                body.len()
            )
            .into(),
        ));
    } else {
        Box::new(body)
    };
    if plain.fill_buf().map_err(unread)?.starts_with(BOM) {
        plain.consume(BOM.len());
    }
    Ok(plain)
}

/// What a failure to read the file's bytes is.
pub(super) fn unread(err: impl Into<Arc<io::Error>>) -> ParseError {
    let err = err.into();
    if err
        .get_ref()
        .is_some_and(<dyn std::error::Error + Send + Sync>::is::<Decompressed>)
    {
        ParseError::TooLarge(Box::new(Decompressed))
    } else {
        ParseError::convert_on("the compressed sitemap does not decompress", err)
    }
}

/// A reader that fails, saying so, once more than `left` bytes came off it.
struct Capped<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.left = self
            .left
            .checked_sub(read as u64)
            .ok_or_else(|| io::Error::other(Decompressed))?;
        Ok(read)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/parsers/sitemap/plain.rs"]
mod tests;
