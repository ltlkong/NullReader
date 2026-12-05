//! The action programs as a kind of seed data ([`nr_shared::seed`]: loaded, uploaded, stored and
//! followed as every kind is; its sets are `worker.seeds.actions`).

mod kind;

pub use kind::{ActionSeed, DOCUMENTS};

/// Seed directories read, for this module's tests (as nr-testing gives them to others).
#[cfg(test)]
#[path = "../../../tests/support/actions/seed.rs"]
pub mod dirs;

#[cfg(test)]
#[path = "../../../tests/unit/actions/seed/mod.rs"]
mod tests;
