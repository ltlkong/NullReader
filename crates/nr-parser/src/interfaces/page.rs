//! A document's page, read once for every parser.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, mpsc};

use bytes::Bytes;
use html_markdown::{ParseOptions, ParsedPage};
use tokio::sync::oneshot;
use url::Url;

use super::{Document, ParseError, Stop};

/// A reading of the page, run on its thread.
type Reading = Box<dyn FnOnce(&mut PageRead<'_>) + Send>;

/// A document's page: cheap to clone, every clone the same page.
#[derive(Clone)]
pub struct DocumentPage {
    inner: Arc<Inner>,
}

struct Inner {
    url: Url,
    body: Bytes,
    charset: Option<String>,
    /// Whether how each element looks is read with its style ([`ParseOptions::looks`]).
    looks: bool,
    stop: Stop,
    /// Where the page's thread takes its readings; none before the first.
    readings: Mutex<Option<mpsc::Sender<Reading>>>,
}

impl fmt::Debug for DocumentPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocumentPage")
            .field("url", &self.inner.url.as_str())
            .field("looks", &self.inner.looks)
            .finish_non_exhaustive()
    }
}

/// The page as a reading on its thread is given it.
pub struct PageRead<'a> {
    text: &'a str,
    url: &'a Url,
    looks: bool,
    stop: &'a Stop,
    parsed: &'a mut Option<ParsedPage>,
}

impl fmt::Debug for PageRead<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PageRead")
            .field("url", &self.url.as_str())
            .field("parsed", &self.parsed.is_some())
            .finish_non_exhaustive()
    }
}

impl PageRead<'_> {
    /// The page's text: its bytes decoded by the charset its reply named.
    pub fn text(&self) -> &str {
        self.text
    }

    /// What tells the reading to stop.
    pub fn stop(&self) -> &Stop {
        self.stop
    }

    /// The page parsed: at the first reading that asks, once a document.
    ///
    /// # Errors
    /// [`ParseError::Canceled`] once the document's stop is told.
    pub fn parsed(&mut self) -> Result<&ParsedPage, ParseError> {
        let parsed = if let Some(parsed) = self.parsed.take() {
            parsed
        } else {
            self.stop.check()?;
            let told = || self.stop.told();
            ParsedPage::parse(
                self.text,
                self.url,
                &ParseOptions {
                    looks: self.looks,
                    stop: Some(&told),
                },
            )
            .map_err(|_stopped| ParseError::Canceled)?
        };
        Ok(self.parsed.insert(parsed))
    }
}

impl DocumentPage {
    /// The page of `doc`, its looks read with it when `looks`.
    pub fn new(doc: &Document, looks: bool) -> Self {
        Self {
            inner: Arc::new(Inner {
                url: doc.url.clone(),
                body: doc.body.clone(),
                charset: doc.charset.clone(),
                looks,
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
    pub async fn read<R, F>(&self, name: &'static str, read: F) -> Result<R, ParseError>
    where
        R: Send + 'static,
        F: FnOnce(&mut PageRead<'_>) -> Result<R, ParseError> + Send + 'static,
    {
        let (answer, answered) = oneshot::channel();
        let reading: Reading = Box::new(move |page| {
            let read = catch_unwind(AssertUnwindSafe(|| read(page))).unwrap_or_else(|_panic| {
                Err(ParseError::Convert(format!(
                    "{name}: its reading of the page panicked"
                )))
            });
            // The parser that asked may have gone (its parse cancelled).
            let _gone = answer.send(read);
        });
        self.readings()
            .send(reading)
            .map_err(|_| ParseError::Convert(format!("{name}: the page's thread ended")))?;
        answered
            .await
            .map_err(|_| ParseError::Convert(format!("{name}: the page's thread ended")))?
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
                let (url, body, charset, looks, stop) = (
                    inner.url.clone(),
                    inner.body.clone(),
                    inner.charset.clone(),
                    inner.looks,
                    inner.stop.clone(),
                );
                tokio::task::spawn_blocking(move || {
                    let text = html_encoding::decode(&body, charset.as_deref());
                    let mut parsed = None;
                    for reading in taken {
                        reading(&mut PageRead {
                            text: &text,
                            url: &url,
                            looks,
                            stop: &stop,
                            parsed: &mut parsed,
                        });
                    }
                });
                send
            })
            .clone()
    }
}
