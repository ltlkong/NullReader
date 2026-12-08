//! The standard scraper that every scraper kind runs: the judge
//! ([`judge`]), the actions module ([`actions`]) and the interfaces tool
//! adaptors implement ([`interfaces`]). A scraper crate
//! (`crates/nr-scraper-<kind>`) only assembles an engine from its tools'
//! adaptors, between the one start every scraper has: [`RuntimeConfig::load`]
//! and its own sections, [`Scraper::start`], its engine, [`Scraper::serve`].
//! So every scraper behaves the same.
//!
//! Exactly one `step_finished` is sent per picked step, and the judge runs before anything is
//! stored.

// The stand-ins of `tests/support/` that nr-testing compiles too name this crate by its name.
#[cfg(test)]
extern crate self as nr_scraper;

pub mod actions;
pub mod content;
pub mod engine;
pub mod interfaces;
pub mod judge;
pub mod net;
mod runtime;
mod warm;

pub use engine::heavy::{HeavyBrowser, HeavyEngine, HeavySizes, OnBrowserLost};
pub use engine::light::{LightEngine, LightRenderer, LightSizes, Renderer};
pub use engine::{Equipment, FetchedPage, OutputFile, Release, ScrapeEngine};
pub use runtime::{LightConfig, RuntimeConfig, Scraper};
