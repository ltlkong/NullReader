//! The `markdown` parser: readable representations of a page.

mod helpers;
mod outputs;
mod services;

pub(super) use services::dispatch::MarkdownParser;
