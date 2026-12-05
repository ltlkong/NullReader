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
pub use interfaces::{
    Asked, Document, DocumentPage, ElementTraces, OutputSink, Outputs, PageRead, ParseError,
    Parser, Snapshot, Stop,
};
pub use page::{
    FramePart, LeavingOut, ListSide, NoticeLists, PageCaller, PageLink, PageNotices, PageParts,
    PageReading, Pages, Paging, ParserSeed, Refused,
};
pub use parsers::Parsers;
