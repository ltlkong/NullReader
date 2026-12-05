//! The `links` parser: every page a page links to, once, with where its links stand, and the next
//! and previous page.

mod outputs;
mod services;

pub(super) use services::dispatch::LinksParser;
