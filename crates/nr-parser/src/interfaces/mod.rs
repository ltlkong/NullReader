//! The interface a parser type implements, and what it is given.

mod asked;
mod document;
mod outputs;
mod page;
mod stop;

/// What a task asks of its page, and element traces in memory, for this crate's tests.
#[cfg(test)]
#[path = "../../tests/support/interfaces/asked.rs"]
pub(crate) mod asks;
/// An output sink in memory for this crate's tests.
#[cfg(test)]
#[path = "../../tests/support/interfaces/outputs.rs"]
pub(crate) mod sink;

use async_trait::async_trait;
use nr_shared::model::{ContentKind, FormatSpec};

pub use asked::{Asked, ElementTraces};
pub use document::{Document, Snapshot};
pub use outputs::{OutputSink, Outputs};
pub use page::{DocumentPage, PageRead};
pub use stop::Stop;

/// Why a parser's conversion of a document did not finish.
#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    /// The receiving side went away (cancelled, or the upload failed).
    #[error("output closed")]
    OutputClosed,
    /// The input is larger than this parser takes.
    #[error("{0}")]
    TooLarge(String),
    /// The converter failed on the document; the message says why.
    #[error("conversion failed: {0}")]
    Convert(String),
    /// Told to stop ([`Document::stop`]).
    #[error("canceled")]
    Canceled,
}

/// A parser of the family: turns a step's whole file, of a kind it reads, into one or more outputs.
#[async_trait]
pub trait Parser: Send + Sync + 'static {
    /// Its name, in what it logs.
    fn name(&self) -> &'static str;

    /// The kinds of file it reads (as a scraper tells a reply's kind, by name).
    fn accepts(&self) -> &'static [ContentKind];

    /// Every output type this parser can produce, each declared with the properties of its files.
    fn outputs(&self) -> &'static [FormatSpec];

    /// Whether it reads how the page's elements look ([`html_markdown::ParseOptions::looks`]).
    fn reads_looks(&self) -> bool {
        false
    }

    /// Convert `doc`, writing each format it makes to its sink in `out` as soon as data is
    /// available.
    async fn convert(
        &self,
        doc: Document,
        page: DocumentPage,
        out: Outputs,
    ) -> Result<(), ParseError>;
}
