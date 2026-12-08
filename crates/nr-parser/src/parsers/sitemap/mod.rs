//! The `sitemap` parser: the files a robots.txt or a sitemap index names and the addresses a
//! sitemap lists, for crawl and map walks, read as a stream.

mod plain;
mod robots;
mod shape;
mod text;
mod xml;

use std::collections::HashSet;
use std::io::{self, BufRead};
use std::rc::Rc;

use async_trait::async_trait;
use nr_shared::model::{ContentKind, FormatSpec};
use url::Url;

use self::shape::SitemapPart;
use crate::interfaces::blocking;
use crate::{Document, DocumentPage, Makes, OutputSink, Outputs, ParseError, Parser, Stop};

/// The kinds of file it reads, the reply as it came, its body with its content encoding undone.
const INPUT: &[ContentKind] = &[
    ContentKind::from_static("xml"),
    ContentKind::from_static("text"),
    ContentKind::from_static("other"),
    ContentKind::from_static("html"),
];

/// JSON: the sitemap files a robots.txt or a sitemap index names, the addresses a sitemap lists.
pub(crate) const SITEMAP: FormatSpec = FormatSpec::new("sitemap", "json", "application/json", true);

const MAKES: &[Makes] = &[Makes {
    format: SITEMAP,
    of: INPUT,
}];

pub(crate) struct SitemapParser;

#[async_trait]
impl Parser for SitemapParser {
    fn makes(&self) -> &'static [Makes] {
        MAKES
    }

    /// A sitemap is read as a file, as it streams: no page of it.
    async fn convert(
        &self,
        doc: Document,
        _page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let [sink] = out.take([&SITEMAP.format]);
        match sink {
            Some(sink) => run(doc, sink).await,
            None => Ok(()),
        }
    }
}

/// What the file names, as JSON, written to `sink`.
async fn run(doc: Document, sink: OutputSink) -> Result<(), ParseError> {
    let Document {
        url, body, stop, ..
    } = doc;
    let json = blocking("sitemap", stop, move |stop| {
        Ok(of_file(&body, url.as_ref(), stop)?.to_json())
    })
    .await?;
    sink.write(json).await
}

/// How many entries or lines are read between two askings of the stop.
const ASK_EVERY: usize = 256;

/// What the sitemap file `body`, as it came from `file` (the address its reply came from; none for
/// a file with no address, which is no robots.txt and names only addresses it writes whole), names.
///
/// # Errors
/// [`ParseError::TooLarge`] for a file of more than the protocol's bound, as it came or
/// decompressed.
fn of_file(body: &[u8], file: Option<&Url>, stop: &Stop) -> Result<SitemapPart, ParseError> {
    let mut bytes = plain::bytes(body)?;
    if let Some(robots) = file.filter(|file| file.path() == robots::PATH) {
        return robots::read(bytes, robots);
    }
    match first_past_white(&mut bytes).map_err(plain::unread)? {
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

/// The addresses a file names, each kept once, in the order first found, each held once.
#[derive(Debug, Default)]
struct Found {
    seen: HashSet<Rc<str>>,
    order: Vec<Rc<str>>,
}

impl Found {
    /// Keep `address` unless it was found before.
    fn add(&mut self, address: Url) {
        let address: Rc<str> = Rc::from(String::from(address));
        if self.seen.insert(address.clone()) {
            self.order.push(address);
        }
    }

    /// Whether none was found.
    fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The addresses, in the order first found.
    fn into_list(self) -> Vec<Rc<str>> {
        self.order
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/parsers/sitemap/mod.rs"]
mod tests;
