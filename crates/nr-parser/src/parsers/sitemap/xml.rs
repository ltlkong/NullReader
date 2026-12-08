//! An XML sitemap read as a stream of events (`quick-xml`).

use std::io::BufRead;

use quick_xml::Reader;
use quick_xml::escape::resolve_xml_entity;
use quick_xml::events::{BytesRef, BytesStart, Event};
use url::Url;

use super::Found;
use super::shape::SitemapPart;
use super::{ASK_EVERY, plain};
use crate::{ParseError, Stop};
use doc_markdown::address::web_address;

/// What the XML sitemap `bytes`, at `file`, names: an index's files or a sitemap's addresses.
///
/// # Errors
/// [`ParseError::Convert`] for XML not well formed, a document of another root, or one that came
/// compressed and does not decompress.
pub(super) fn read(
    bytes: impl BufRead,
    file: Option<&Url>,
    stop: &Stop,
) -> Result<SitemapPart, ParseError> {
    let mut xml = Reader::from_reader(bytes);
    let mut buf = Vec::new();
    let mut reading = Reading {
        file,
        stop,
        root: None,
        depth: 0,
        entry_open: false,
        loc: None,
        found: Found::default(),
        entries: 0,
    };
    loop {
        let event = match xml.read_event_into(&mut buf) {
            Ok(event) => event,
            Err(quick_xml::Error::Io(err)) => return Err(plain::unread(err)),
            Err(err) => {
                return Err(ParseError::convert_on(
                    format!("not well-formed XML at byte {}", xml.error_position()),
                    err,
                ));
            }
        };
        match event {
            Event::Start(element) => reading.open(&element)?,
            Event::Empty(element) => {
                reading.open(&element)?;
                reading.close()?;
            }
            Event::End(_) => reading.close()?,
            Event::Text(text) => reading.text(&text)?,
            Event::CData(data) => reading.text(&data.into_inner())?,
            Event::GeneralRef(reference) => reading.reference(&reference)?,
            Event::Eof => break,
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => {}
        }
        buf.clear();
    }
    reading.end()
}

/// The two roots of a sitemap file (sitemaps.org protocol).
#[derive(Clone, Copy)]
enum Root {
    /// `<sitemapindex>`: sitemap files.
    Index,
    /// `<urlset>`: pages.
    Set,
}

impl Root {
    fn of(name: &str) -> Option<Self> {
        match name {
            "sitemapindex" => Some(Root::Index),
            "urlset" => Some(Root::Set),
            _ => None,
        }
    }

    /// The element it lists its entries in.
    fn entry(self) -> &'static str {
        match self {
            Root::Index => "sitemap",
            Root::Set => "url",
        }
    }
}

/// Where the reading of a document stands.
struct Reading<'a> {
    /// The file's address, which its addresses resolve against; none for a file with no address.
    file: Option<&'a Url>,
    stop: &'a Stop,
    /// Its root, once it opened.
    root: Option<Root>,
    /// How many elements are open.
    depth: usize,
    /// Whether the element open right under the root is an entry whose `<loc>` has not been read
    /// yet.
    entry_open: bool,
    /// The text of the `<loc>` being read; none outside one.
    loc: Option<String>,
    found: Found,
    /// The entries whose `<loc>` was read, to ask the stop now and then.
    entries: usize,
}

impl Reading<'_> {
    /// An element opened.
    fn open(&mut self, element: &BytesStart<'_>) -> Result<(), ParseError> {
        self.depth += 1;
        let name = element.local_name();
        let name: &str = name.as_ref();
        match self.depth {
            1 if self.root.is_some() => return Err(ill_formed("a second root element")),
            1 => {
                self.root = Some(Root::of(name).ok_or_else(|| {
                    ParseError::convert(format!("no sitemap: an XML document of the root <{name}>"))
                })?);
            }
            2 => self.entry_open = self.root.is_some_and(|root| root.entry() == name),
            3 if self.entry_open && name == "loc" => self.loc = Some(String::new()),
            _ => {}
        }
        Ok(())
    }

    /// The element open last closed: an entry's first `<loc>` gives its address.
    fn close(&mut self) -> Result<(), ParseError> {
        if self.depth == 3
            && let Some(loc) = self.loc.take()
        {
            let written = loc.trim();
            if !written.is_empty()
                && let Some(address) = web_address(written, self.file)
            {
                self.found.add(address);
            }
            self.entry_open = false;
            self.entries += 1;
            if self.entries.is_multiple_of(ASK_EVERY) {
                self.stop.check()?;
            }
        }
        self.depth -= 1;
        Ok(())
    }

    /// Text or CDATA: a `<loc>`'s is its address; outside the root, only white space may stand.
    fn text(&mut self, text: &str) -> Result<(), ParseError> {
        if let Some(loc) = &mut self.loc {
            loc.push_str(text);
        } else if self.depth == 0 && !text.trim().is_empty() {
            return Err(ill_formed("text outside its root element"));
        }
        Ok(())
    }

    /// A reference to a character or to one of XML's own entities.
    fn reference(&mut self, reference: &BytesRef<'_>) -> Result<(), ParseError> {
        let mut character = [0_u8; 4];
        let text: &str = match reference.resolve_char_ref() {
            Ok(Some(c)) => c.encode_utf8(&mut character),
            Ok(None) => resolve_xml_entity(reference).ok_or_else(|| {
                ill_formed(&format!("an entity it does not define, &{};", &**reference))
            })?,
            Err(err) => return Err(ParseError::convert_on("not well-formed XML", err)),
        };
        self.text(text)
    }

    /// The document ended: what it names, once its root closed.
    fn end(self) -> Result<SitemapPart, ParseError> {
        let Some(root) = self.root else {
            return Err(ill_formed("no root element"));
        };
        if self.depth > 0 {
            return Err(ill_formed("it ends before its elements close"));
        }
        let list = self.found.into_list();
        Ok(match root {
            Root::Index => SitemapPart {
                sitemaps: list,
                urls: Vec::new(),
                robots: None,
            },
            Root::Set => SitemapPart {
                sitemaps: Vec::new(),
                urls: list,
                robots: None,
            },
        })
    }
}

/// XML that is not well formed, `why` saying how.
fn ill_formed(why: &str) -> ParseError {
    ParseError::convert(format!("not well-formed XML: {why}"))
}
