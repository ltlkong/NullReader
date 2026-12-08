//! A document's page, read once for every parser; and a file's reading on a blocking thread.

use std::cell::OnceCell;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, mpsc};

use bytes::Bytes;
use doc_markdown::{LinkedSheet, ParseOptions, ParsedPage};
use page_reading::{Dom, PathSets};
use tokio::sync::oneshot;
use url::Url;

use super::{Document, ParseError, Sheet, Stop};

/// A reading of the page, run on its thread.
type Reading = Box<dyn FnOnce(&PageRead<'_>) + Send>;

/// A document's page: cheap to clone, every clone the same page.
#[derive(Clone)]
pub(crate) struct DocumentPage {
    inner: Arc<Inner>,
}

struct Inner {
    url: Option<Url>,
    body: Bytes,
    charset: Option<String>,
    /// Whether how each element looks is read with its style ([`ParseOptions::looks`]).
    looks: bool,
    /// The style sheets the page links to, read with its style for how it looks alone.
    sheets: Vec<Sheet>,
    stop: Stop,
    /// Where the page's thread takes its readings; none before the first.
    readings: Mutex<Option<mpsc::Sender<Reading>>>,
}

impl fmt::Debug for DocumentPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocumentPage")
            .field("url", &self.inner.url.as_ref().map(Url::as_str))
            .field("looks", &self.inner.looks)
            .finish_non_exhaustive()
    }
}

/// The page as a reading on its thread is given it: what the page's thread made of it, each made at
/// the first reading that asks, once a document.
pub(crate) struct PageRead<'a> {
    /// The page's bytes, decoded by `charset` (the one its reply named) only to be parsed.
    body: &'a [u8],
    charset: Option<&'a str>,
    url: Option<&'a Url>,
    looks: bool,
    sheets: &'a [LinkedSheet<'a>],
    stop: &'a Stop,
    parsed: &'a OnceCell<ParsedPage>,
    dom: &'a OnceCell<(Dom<'a>, PathSets)>,
}

impl fmt::Debug for PageRead<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PageRead")
            .field("url", &self.url.map(Url::as_str))
            .field("parsed", &self.parsed.get().is_some())
            .finish_non_exhaustive()
    }
}

impl<'a> PageRead<'a> {
    /// What tells the reading to stop.
    pub(crate) fn stop(&self) -> &'a Stop {
        self.stop
    }

    /// The page parsed, by its text decoded by the charset its reply named.
    ///
    /// # Errors
    /// [`ParseError::Canceled`] once the document's stop is told.
    pub(crate) fn parsed(&self) -> Result<&'a ParsedPage, ParseError> {
        if let Some(parsed) = self.parsed.get() {
            return Ok(parsed);
        }
        let looks = self.looks.then_some(self.sheets);
        let text = html_encoding::decode(self.body, self.charset);
        let parsed = parse_page(&text, self.url, looks, self.stop)?;
        Ok(self.parsed.get_or_init(|| parsed))
    }

    /// The page's body indexed ([`Dom`]), and the tag paths of its elements ([`PathSets`]).
    ///
    /// # Errors
    /// [`ParseError::Canceled`] once the document's stop is told.
    pub(crate) fn dom(&self) -> Result<(&'a Dom<'a>, &'a PathSets), ParseError> {
        if let Some((dom, paths)) = self.dom.get() {
            return Ok((dom, paths));
        }
        let dom = Dom::build(self.parsed()?);
        self.stop.check()?;
        let paths = PathSets::compute(&dom);
        self.stop.check()?;
        let (dom, paths) = self.dom.get_or_init(|| (dom, paths));
        Ok((dom, paths))
    }
}

/// `text`, a page's at `url` (none for a file with no address), parsed, how it looks read with it
/// when `looks` gives the style sheets it links to (none, or some), until `stop` is told.
///
/// # Errors
/// [`ParseError::Canceled`] once `stop` is told.
pub(crate) fn parse_page(
    text: &str,
    url: Option<&Url>,
    looks: Option<&[LinkedSheet<'_>]>,
    stop: &Stop,
) -> Result<ParsedPage, ParseError> {
    stop.check()?;
    let told = || stop.told();
    ParsedPage::parse(
        text,
        url,
        &ParseOptions {
            looks: looks.is_some(),
            sheets: looks.unwrap_or_default(),
            stop: Some(&told),
        },
    )
    .map_err(|_stopped| ParseError::Canceled)
}

impl DocumentPage {
    /// The page of `doc`, its looks read with it, and with them the style sheets it links to,
    /// when `looks`.
    pub(crate) fn new(doc: &Document, looks: bool) -> Self {
        Self {
            inner: Arc::new(Inner {
                url: doc.url.clone(),
                body: doc.body.clone(),
                charset: doc.charset.clone(),
                looks,
                sheets: if looks {
                    doc.sheets.clone()
                } else {
                    Vec::new()
                },
                stop: doc.stop.clone(),
                readings: Mutex::new(None),
            }),
        }
    }

    /// `read` run on the page's thread, by the parser `name`: what it returns, or why it failed.
    ///
    /// # Errors
    /// What `read` fails with; [`ParseError::Convert`] when it panicked or the page's thread ended
    /// before it ran.
    pub(crate) async fn read<R, F>(&self, name: &'static str, read: F) -> Result<R, ParseError>
    where
        R: Send + 'static,
        F: FnOnce(&PageRead<'_>) -> Result<R, ParseError> + Send + 'static,
    {
        let (answer, answered) = oneshot::channel();
        let reading: Reading = Box::new(move |page| {
            let read = catch_unwind(AssertUnwindSafe(|| read(page))).unwrap_or_else(|_panic| {
                Err(ParseError::convert(format!(
                    "{name}: its reading of the page panicked"
                )))
            });
            // The parser that asked may have gone (its parse cancelled).
            let _gone = answer.send(read);
        });
        self.readings()
            .send(reading)
            .map_err(|_| ParseError::convert(format!("{name}: the page's thread ended")))?;
        answered
            .await
            .map_err(|_| ParseError::convert(format!("{name}: the page's thread ended")))?
    }

    /// Where the page's thread takes its readings: started at the first.
    fn readings(&self) -> mpsc::Sender<Reading> {
        let mut readings = self
            .inner
            .readings
            .lock()
            .expect("a page's readings are sent with no panic under the lock");
        readings
            .get_or_insert_with(|| {
                let (send, taken) = mpsc::channel::<Reading>();
                let inner = &self.inner;
                let (url, body, charset, looks, sheets, stop) = (
                    inner.url.clone(),
                    inner.body.clone(),
                    inner.charset.clone(),
                    inner.looks,
                    inner.sheets.clone(),
                    inner.stop.clone(),
                );
                tokio::task::spawn_blocking(move || {
                    // A sheet's text: its byte order mark's, else UTF-8.
                    let texts: Vec<(String, String)> = sheets
                        .iter()
                        .map(|sheet| {
                            (
                                sheet.url.clone(),
                                html_encoding::decode_text(&sheet.body, None).into_owned(),
                            )
                        })
                        .collect();
                    let linked: Vec<LinkedSheet<'_>> = texts
                        .iter()
                        .map(|(url, text)| LinkedSheet { url, text })
                        .collect();
                    let parsed = OnceCell::new();
                    let dom = OnceCell::new();
                    for reading in taken {
                        reading(&PageRead {
                            body: &body,
                            charset: charset.as_deref(),
                            url: url.as_ref(),
                            looks,
                            sheets: &linked,
                            stop: &stop,
                            parsed: &parsed,
                            dom: &dom,
                        });
                    }
                });
                send
            })
            .clone()
    }
}

/// `read`, the reading of a file that is no page by the parser `name`, run on a blocking thread:
/// what it makes, or why it failed. Such a reading cannot be told to stop, so `stop` is asked
/// before it and after.
///
/// # Errors
/// What `read` fails with; [`ParseError::Canceled`] once `stop` is told; [`ParseError::Convert`]
/// when its thread panicked.
pub(crate) async fn blocking<R, F>(name: &'static str, stop: Stop, read: F) -> Result<R, ParseError>
where
    R: Send + 'static,
    F: FnOnce(&Stop) -> Result<R, ParseError> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        stop.check()?;
        let made = read(&stop)?;
        stop.check()?;
        Ok(made)
    })
    .await
    .map_err(|join| ParseError::convert_on(name, join))?
}
