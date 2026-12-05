//! Site templates as stored: URL patterns of similar pages per origin, kept in Valkey with the rest
//! of what is learned.

mod file;
#[cfg(test)]
#[path = "../../tests/support/templates/memory.rs"]
mod memory;
mod model;
mod store;

#[cfg(test)]
#[path = "../../tests/live/templates/mod.rs"]
mod live;

pub use file::{file, filed};
#[cfg(test)]
pub use memory::MemoryTemplateStore;
pub use model::{MERGED_KEPT_MS, ONE_PAGE_KEPT_MS, StoredTemplate, kept_for_ms};
#[cfg(test)]
pub(crate) use store::sample;
pub use store::{Applied, OriginTemplates, TemplateChange, TemplateStore, VERSION_FIELD};
