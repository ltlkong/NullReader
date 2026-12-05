//! Judges for tests ([`nr_scraper::judge`]).

pub mod cases;
pub mod conformance;
#[path = "../../../nr-scraper/tests/support/judge/judges.rs"]
mod judges;

use std::path::{Path, PathBuf};

pub use judges::*;

/// The folder of the base seed directory's cases (see [`cases`]).
pub fn base_cases() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../nr-scraper/tests/fixtures/judge/cases")
}
