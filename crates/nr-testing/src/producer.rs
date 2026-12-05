//! A worker's storage API on a loopback port, for the output path of scrapers and parsers
//! ([`nr_shared::producer`]).

#[path = "../../nr-shared/tests/support/producer/worker.rs"]
mod worker;

pub use worker::*;
