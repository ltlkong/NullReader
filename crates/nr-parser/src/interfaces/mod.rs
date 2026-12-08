//! The interface a parser type implements, and what it is given.

mod document;
mod outputs;
mod page;

/// What a task asks of its page, and element traces in memory, for this crate's tests.
#[cfg(test)]
#[path = "../../tests/support/interfaces/document.rs"]
pub(crate) mod asks;
/// An output sink in memory for this crate's tests.
#[cfg(test)]
#[path = "../../tests/support/interfaces/outputs.rs"]
pub(crate) mod sink;

use async_trait::async_trait;
use nr_shared::model::{ContentKind, FormatSpec};

pub(crate) use document::{Asked, Document, ElementTraces, Sheet, Snapshot, Stop};
pub(crate) use outputs::{OutputSink, Outputs};
pub(crate) use page::{DocumentPage, PageRead, blocking, parse_page};

/// A [`ParseError`]'s cause: the error met, or the words that say what failed where none was.
pub(crate) type Cause = Box<dyn std::error::Error + Send + Sync>;

/// Why a parser's conversion of a document did not finish.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ParseError {
    /// The receiving side went away (cancelled, or the upload failed).
    #[error("output closed")]
    OutputClosed,
    /// The input is larger than this parser takes; its cause says how.
    #[error(transparent)]
    TooLarge(Cause),
    /// The converter failed on the document; its cause says why.
    #[error(transparent)]
    Convert(Cause),
    /// Told to stop ([`Document::stop`]).
    #[error("canceled")]
    Canceled,
}

impl ParseError {
    /// The converter failed, `why` saying so: no error was met.
    pub(crate) fn convert(why: impl Into<String>) -> Self {
        Self::Convert(why.into().into())
    }

    /// The converter failed at `what`, on the error `cause`.
    pub(crate) fn convert_on(what: impl Into<String>, cause: impl Into<Cause>) -> Self {
        Self::Convert(Box::new(Failed {
            what: what.into(),
            cause: cause.into(),
        }))
    }
}

/// What failed, in a parser's words, and the error it met.
#[derive(Debug, thiserror::Error)]
#[error("{what}")]
struct Failed {
    what: String,
    #[source]
    cause: Cause,
}

/// An output a parser makes, and the kinds of file it makes it of.
#[derive(Debug)]
pub(crate) struct Makes {
    /// The output, declared with the properties of its files.
    pub(crate) format: FormatSpec,
    /// The kinds of file it is made of (as a scraper tells a reply's kind, by name).
    pub(crate) of: &'static [ContentKind],
}

/// A parser of the family: turns a step's whole file, of a kind it reads, into one or more outputs.
#[async_trait]
pub(crate) trait Parser: Send + Sync + 'static {
    /// Every output it makes, each with the kinds of file it is made of: the kinds it reads are
    /// theirs.
    fn makes(&self) -> &'static [Makes];

    /// Whether it reads how the page's elements look ([`doc_markdown::ParseOptions::looks`]).
    fn reads_looks(&self) -> bool {
        false
    }

    /// Convert `doc`, writing each format it makes to its sink in `out` as soon as data is
    /// available; `page` is its page when the file is one (its kind a page's), none for any other
    /// file, which is read as its bytes.
    async fn convert(
        &self,
        doc: Document,
        page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError>;
}
