//! A site's robots.txt, read for the sitemaps its `Sitemap:` lines name.

use std::io::BufRead;

use url::Url;

use super::found::Found;
use super::plain;
use super::shape::SitemapPart;
use crate::ParseError;
use html_markdown::address::web_address;

/// Where a site's robots.txt stands (RFC 9309): a file of that path is read for its `Sitemap:`
/// lines.
pub(super) const PATH: &str = "/robots.txt";

/// The most of a robots.txt's text given: RFC 9309's least a crawler reads, 500 KiB.
const MOST_TEXT_BYTES: usize = 500 * 1024;

/// The sitemaps the robots.txt `bytes`, at `file`, names, each resolved against `file`, each once,
/// in the order they stand.
///
/// # Errors
/// [`ParseError::Convert`] for a file `texting_robots` does not read, or one that came compressed
/// and does not decompress.
pub(super) fn read(mut bytes: impl BufRead, file: &Url) -> Result<SitemapPart, ParseError> {
    let mut text = Vec::new();
    bytes
        .read_to_end(&mut text)
        .map_err(|err| plain::unread(&err))?;
    let robots = texting_robots::Robot::new("*", &text)
        .map_err(|err| ParseError::Convert(format!("the robots.txt does not read: {err:#}")))?;
    let mut found = Found::default();
    for written in &robots.sitemaps {
        if let Some(address) = web_address(written, file) {
            found.add(address);
        }
    }
    Ok(SitemapPart {
        sitemaps: found.into_list(),
        urls: Vec::new(),
        robots: Some(kept(&text)),
    })
}

/// The text of a robots.txt read as `text`.
fn kept(text: &[u8]) -> String {
    let head = if text.len() <= MOST_TEXT_BYTES {
        text
    } else {
        let within = &text[..MOST_TEXT_BYTES];
        let end = within
            .iter()
            .rposition(|&byte| byte == b'\n' || byte == b'\r')
            .map_or(0, |at| at + 1);
        &within[..end]
    };
    String::from_utf8_lossy(head).into_owned()
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/sitemap/outputs/sitemap/robots.rs"]
mod tests;
