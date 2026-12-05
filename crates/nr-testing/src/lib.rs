//! Shared test support, a dev-dependency only: in-memory stand-ins for the
//! storage interfaces, a loopback worker API (`producer`), judges and their
//! corpus checks (`judge`, `markdown`), action programs, a counting
//! allocator (`alloc`), log capture (`logs`), a fixed capacity (`machine`)
//! and a scratch Postgres for live tests (`records`).

#![allow(
    clippy::unwrap_used,
    reason = "test support: a failed unwrap fails the test that called it"
)]

// The shared files name this crate by its name too.
extern crate self as nr_testing;

pub mod actions;
pub mod alloc;
pub mod counts;
pub mod element_traces;
pub mod engine;
/// Made-up formats: a test scraper's document, what test parsers make of it, and a binary file only
/// a test heavy scraper outputs.
#[path = "../../nr-shared/tests/support/model/format.rs"]
pub mod formats;
pub mod judge;
/// Made-up scraper kinds, light and heavy.
#[path = "../../nr-shared/tests/support/model/kind.rs"]
pub mod kinds;
pub mod learning;
pub mod lease;
pub mod logs;
/// A capacity of a given number of places.
#[path = "../../nr-shared/tests/support/machine/places.rs"]
pub mod machine;
pub mod markdown;
pub mod parser;
pub mod pool;
pub mod producer;
pub mod proxy_pool;
pub mod records;
pub mod registry;
pub mod resources;
pub mod sched;
pub mod seed;
pub mod sessions;
pub mod site;
pub mod tasks;
pub mod templates;
