//! The standard contract of producers: scrapers and parsers.

mod declaration;
pub mod matching;
#[cfg(feature = "server")]
mod output;
#[cfg(test)]
#[path = "../../tests/support/producer/worker.rs"]
pub mod worker;

pub use declaration::{AcceptedKind, Accepts, Declaration};
pub use matching::{Assignment, Conversion};
#[cfg(feature = "server")]
pub use output::{FileSink, FileStream, OutputClosed, OutputStore, file_channel};
