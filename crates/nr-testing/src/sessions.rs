//! The session pool's store in memory ([`nr_shared::sessions`]).

#[path = "../../nr-shared/tests/support/sessions/memory.rs"]
mod memory;

pub use memory::*;
