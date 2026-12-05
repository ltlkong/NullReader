//! Seed data: one mechanism for every kind.

pub mod fetched;
pub mod files;
mod follow;
mod held;
mod kind;
#[cfg(test)]
#[path = "../../tests/support/seed/memory.rs"]
mod memory;
mod sets;
mod store;

#[cfg(test)]
#[path = "../../tests/unit/seed/mod.rs"]
mod tests;

pub use follow::{LoadError, Take, follow, load, take};
pub use held::{HeldFetched, HeldSet};
pub use kind::{Docs, NamedSet, SeedKind, read};
#[cfg(test)]
pub use memory::MemorySeedStore;
pub use sets::{
    Applied, SeedSets, SetApplied, SetDir, SetListed, SetUpload, SetsListed, StartError,
    UploadError, check_sets, is_valid_name, upload,
};
pub use store::{SeedStore, Stored, Swap};

/// A version stamp: unique, so a reader holding any other one reads again.
pub fn new_version() -> String {
    uuid::Uuid::now_v7().to_string()
}
