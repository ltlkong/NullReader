//! The page side of the parsers' base seed.

#[path = "../../nr-parser/tests/support/page/mod.rs"]
mod pages;

pub use pages::{pages, pages_with_list, parsed};
