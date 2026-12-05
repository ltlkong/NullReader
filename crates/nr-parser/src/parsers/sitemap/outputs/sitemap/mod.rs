//! `sitemap`: what a sitemap file names, read as a stream.

mod found;
mod plain;
mod robots;
mod shape;
mod text;
mod xml;

use std::io::{self, BufRead};

use url::Url;

pub(crate) use self::shape::SitemapPart;
use crate::{ParseError, Stop};

/// How many entries or lines are read between two askings of the stop.
const ASK_EVERY: usize = 256;

/// What the sitemap file `body`, as it came from `file` (the address its reply came from), names.
///
/// # Errors
/// [`ParseError::TooLarge`] for a file of more than the protocol's bound, as it came or
/// decompressed.
pub(crate) fn of_file(body: &[u8], file: &Url, stop: &Stop) -> Result<SitemapPart, ParseError> {
    let mut bytes = plain::bytes(body)?;
    if file.path() == robots::PATH {
        return robots::read(bytes, file);
    }
    match first_past_white(&mut bytes).map_err(|err| plain::unread(&err))? {
        Some(b'<') => xml::read(bytes, file, stop),
        _ => text::read(bytes, stop),
    }
}

/// Reads the white space at the start of `bytes` off it, and gives the first byte past it, left to
/// read.
fn first_past_white(bytes: &mut dyn BufRead) -> io::Result<Option<u8>> {
    loop {
        let available = bytes.fill_buf()?;
        if available.is_empty() {
            return Ok(None);
        }
        let (white, first) = match available
            .iter()
            .position(|byte| !byte.is_ascii_whitespace())
        {
            Some(at) => (at, Some(available[at])),
            None => (available.len(), None),
        };
        bytes.consume(white);
        if first.is_some() {
            return Ok(first);
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/sitemap/outputs/sitemap/mod.rs"]
mod tests;
