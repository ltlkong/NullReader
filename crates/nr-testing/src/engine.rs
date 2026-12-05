//! The resource store's bodies in memory, and an engine with what the runtime gives it with each
//! step ([`nr_scraper::engine`]).

#[path = "../../nr-scraper/tests/support/engine/equipped.rs"]
mod equipped;
#[path = "../../nr-scraper/tests/support/engine/requests/resources/memory.rs"]
mod memory;

pub use equipped::*;
pub use memory::*;
