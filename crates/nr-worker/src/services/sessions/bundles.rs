//! Session bundles are deleted when they expire.

use std::sync::Arc;

use nr_shared::sched::{self, TimetableStore};
use nr_shared::stores::BusError;
use nr_shared::time::Clock;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::services::storage::{self, StorageService};

/// The name of the bundles' timetable.
pub(super) const TIMETABLE: &str = "session-bundles";

/// A stored bundle, as the timetable names it: its key, which places it
/// ([`StorageService::placed`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Stored {
    pub storage_key: String,
}

/// The stored bundles' timetable.
#[derive(Clone)]
pub(super) struct Bundles {
    timetable: Arc<dyn TimetableStore>,
}

impl Bundles {
    /// On the timetable [`TIMETABLE`].
    pub(super) fn new(timetable: Arc<dyn TimetableStore>) -> Self {
        Self { timetable }
    }

    /// `bundle` is stored and expires at `at_ms` (unix ms).
    pub(super) async fn stored(&self, bundle: &Stored, at_ms: u64) -> Result<(), BusError> {
        self.timetable.schedule(bundle, at_ms).await
    }
}

/// Delete session bundles when they expire, until `shutdown`.
pub(super) fn spawn(
    storage: StorageService,
    bundles: Bundles,
    clock: Clock,
    shutdown: CancellationToken,
) {
    tokio::spawn(sched::run(
        bundles.timetable,
        clock,
        sched::Taking::Once,
        Vec::new(),
        shutdown,
        move |bundle: Stored, _| {
            let storage = storage.clone();
            async move { delete(&storage, &bundle).await.map_err(storage::failed) }
        },
    ));
}

/// Delete `bundle` from its store (one already gone is deleted).
pub(super) async fn delete(storage: &StorageService, bundle: &Stored) -> anyhow::Result<()> {
    storage.delete(&bundle.storage_key).await
}

#[cfg(test)]
#[path = "../../../tests/unit/services/sessions/bundles.rs"]
mod tests;
