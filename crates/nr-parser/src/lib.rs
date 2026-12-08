//! The parsers and their shared runtime.
//!
//! Only storage keys travel through Valkey, never content.

// The page side for tests names this crate by its name.
#[cfg(test)]
extern crate self as nr_parser;

mod app;
mod config;
mod interfaces;
mod page;
mod parsers;
mod services;

pub use app::run;
pub use config::Config;
pub(crate) use interfaces::{
    Asked, Document, DocumentPage, ElementTraces, Makes, OutputSink, Outputs, PageRead, ParseError,
    Parser, Snapshot, Stop,
};
pub(crate) use page::{FramePart, PageLink, Paging};
pub use page::{LeavingOut, NoticeLists, OnePage, PageParts, Pages, ParserSeed};
pub use parsers::Parsers;
