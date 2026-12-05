//! The `feeds` parser: the feeds and sitemaps a page declares, each once, nothing fetched or
//! guessed.

mod outputs;
mod services;

pub(super) use services::dispatch::FeedsParser;
