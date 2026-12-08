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

pub use follow::{LoadError, Take, follow, take};
pub use held::{Changed, Following, Held, HeldFetched};
pub use kind::{Docs, NamedSet, SeedKind, read};
#[cfg(test)]
pub use memory::MemorySeedStore;
pub use sets::{
    Applied, SeedSets, SetApplied, SetDir, SetUpload, StartError, UploadError, check_sets,
    is_valid_name, listed, upload,
};
pub use store::{SeedStore, Stored, Swap};

/// A version stamp: unique, so a reader holding any other one reads again.
///
/// Random, not read from a clock: only its uniqueness is read.
pub fn new_version() -> String {
    uuid::Builder::from_random_bytes(fastrand::u128(..).to_le_bytes())
        .into_uuid()
        .to_string()
}
