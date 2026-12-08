//! The worker's part of the session pool ([`nr_shared::sessions`]).

mod bundles;
mod exits;
#[cfg(test)]
#[path = "../../../tests/live/services/sessions/mod.rs"]
mod live;

use bytes::Bytes;
use futures::Stream;
use nr_shared::sessions::{KEPT_AT_LEAST_MS, KEPT_AT_MOST_MS};
use nr_shared::storage::StoredBundle;
use nr_shared::stores::Stores;
use nr_shared::time::Clock;
use tokio_util::sync::CancellationToken;

use self::bundles::{Bundles, Stored};
use super::storage::{PutError, StorageService};
use super::upkeep;

/// What a session bundle is stored as.
pub(crate) const SESSION_TYPE: &str = "application/zstd";

/// The session bundles the worker stores, and its part of the pool: the bundles' deletion when
/// they expire and the drop of a gone exit's sessions.
#[derive(Clone)]
pub(crate) struct SessionBundles {
    storage: StorageService,
    bundles: Bundles,
    /// The clock bundles expire by.
    clock: Clock,
}

impl SessionBundles {
    pub(crate) fn new(storage: StorageService, stores: &Stores) -> Self {
        Self {
            storage,
            bundles: Bundles::new(stores.timetable(bundles::TIMETABLE)),
            clock: stores.clock(),
        }
    }

    /// Store a bundle under its scraper's key, kept `keep_ms` (clamped to
    /// [`KEPT_AT_LEAST_MS`]..[`KEPT_AT_MOST_MS`]).
    ///
    /// # Errors
    /// [`PutError::CutOff`] when the body ends in an error.
    pub(crate) async fn store<S, E>(
        &self,
        storage_key: &str,
        keep_ms: u64,
        body: S,
    ) -> Result<StoredBundle, PutError>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: std::error::Error + Send + Sync + 'static,
    {
        if !nr_shared::storage::key::is_session(storage_key) {
            return Err(anyhow::anyhow!("{storage_key} is not a session bundle's key").into());
        }
        let keep_ms = keep_ms.clamp(KEPT_AT_LEAST_MS, KEPT_AT_MOST_MS);
        let expires_at_ms = self.clock.now_ms() + keep_ms;
        let stored = Stored {
            storage_key: storage_key.to_string(),
        };
        self.bundles
            .stored(&stored, expires_at_ms)
            .await
            .map_err(anyhow::Error::from)?;
        self.storage.put(storage_key, SESSION_TYPE, body).await?;
        Ok(StoredBundle {
            storage_key: stored.storage_key,
            expires_at_ms,
        })
    }

    /// Run what the worker does for the pool until `shutdown`.
    pub(crate) fn spawn(&self, stores: &Stores, shutdown: CancellationToken) {
        bundles::spawn(
            self.storage.clone(),
            self.bundles.clone(),
            self.clock,
            shutdown.clone(),
        );
        exits::spawn(
            stores.timetable(upkeep::TIMETABLE),
            stores.proxies(),
            self.clock,
            shutdown,
        );
    }
}
