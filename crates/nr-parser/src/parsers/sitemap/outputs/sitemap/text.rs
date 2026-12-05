//! A text sitemap, read line by line as it comes.

use std::io::BufRead;

use url::Url;

use super::found::Found;
use super::shape::SitemapPart;
use super::{ASK_EVERY, plain};
use crate::{ParseError, Stop};

/// Why a text is no text sitemap.
const NO_LIST: &str = "no sitemap: a text that is no list of addresses";

/// The addresses the text sitemap `bytes` lists.
///
/// # Errors
/// [`ParseError::Convert`] for a text with a line that is no whole web address or with none, or one
/// that came compressed and does not decompress.
pub(super) fn read(mut bytes: impl BufRead, stop: &Stop) -> Result<SitemapPart, ParseError> {
    let mut found = Found::default();
    let mut line = Vec::new();
    let mut lines = 0_usize;
    loop {
        line.clear();
        let read = bytes
            .read_until(b'\n', &mut line)
            .map_err(|err| plain::unread(&err))?;
        if read == 0 {
            break;
        }
        lines += 1;
        if lines.is_multiple_of(ASK_EVERY) {
            stop.check()?;
        }
        // The protocol's one encoding.
        let text = String::from_utf8_lossy(&line);
        let written = text.trim();
        if written.is_empty() {
            continue;
        }
        let address = Url::parse(written)
            .ok()
            .filter(|address| matches!(address.scheme(), "http" | "https"))
            .ok_or_else(|| ParseError::Convert(NO_LIST.into()))?;
        found.add(address);
    }
    if found.is_empty() {
        return Err(ParseError::Convert(NO_LIST.into()));
    }
    Ok(SitemapPart {
        sitemaps: Vec::new(),
        urls: found.into_list(),
        robots: None,
    })
}
