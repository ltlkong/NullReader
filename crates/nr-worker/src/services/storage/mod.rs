//! Object storage over several local staging stores and one remote store.

mod service;
mod set;
mod sync;

/// The storage service on in-memory stores, for the worker's tests.
#[cfg(test)]
#[path = "../../../tests/support/services/storage/mod.rs"]
pub(crate) mod memory;
#[cfg(test)]
#[path = "../../../tests/unit/services/storage/mod.rs"]
mod tests;

pub(crate) use service::{PutError, StorageService};
pub(crate) use set::StorageSet;
pub(crate) use sync::spawn_sync;

use nr_shared::sched::Failed;

/// What a timetable's run that touched the stores makes of `err`.
pub(crate) fn failed(err: anyhow::Error) -> Failed {
    let unanswered = err.chain().any(|cause| {
        let store = cause.downcast_ref::<object_store::Error>().or_else(|| {
            cause
                .downcast_ref::<std::io::Error>()
                .and_then(std::io::Error::get_ref)
                .and_then(|inner| inner.downcast_ref::<object_store::Error>())
        });
        matches!(store, Some(object_store::Error::Generic { .. }))
    });
    if unanswered {
        Failed::Unreached(err.into())
    } else {
        Failed::of(err)
    }
}
