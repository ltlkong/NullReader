//! What a scraper's adaptor of a tool implements, and what it is given to implement it.

pub mod bundle;
pub mod client;
mod context;
mod error;
pub mod helpers;
pub mod tool;

pub use context::{EngineNotes, FetchContext, Noted, PageTimes, Traffic, WayLayer};
pub(crate) use context::{Phase, Signal, WayOpening};
pub use error::{NetError, ScrapeError};
