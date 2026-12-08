//! Session bundles ([`crate::interfaces::bundle`]) moved between a scraper and the worker's part of
//! the session pool, and the scraper's cache of the bundles it loaded.

use std::future::Future;
use std::sync::Arc;

use bytes::Bytes;
use moka::future::Cache;
use nr_shared::api::client::ClientError;
use nr_shared::error::chain;
use nr_shared::held::weigh;
use nr_shared::model::{Failure, FailureReason, ScraperKind, SessionRef, WaitedOn};
use nr_shared::storage::{self, WorkerClient};

use crate::interfaces::bundle::SessionBundle;

/// The largest bundle loaded, packed (unpacked, four times that).
pub(crate) const MOST_BYTES: u64 = 32 * 1024 * 1024;

/// How long (ms) a captured session's bundle is kept when its step names no keep time.
pub(crate) const SESSION_KEEP_MS: u64 = 6 * 3_600_000;

/// Why a pooled session could not be loaded.
#[derive(Debug, Clone, thiserror::Error)]
pub(crate) enum LoadError {
    /// The worker or its storage could not hand it over: a fault of the service, not of the
    /// session.
    #[error("{0}")]
    Unavailable(String),
    /// It is not there any more, or is no bundle this scraper reads: the session itself is
    /// unusable.
    #[error("{0}")]
    Unusable(String),
}

impl LoadError {
    /// The failure of a step planned with `session` that could not load it.
    pub(crate) fn failure(&self, session: &SessionRef) -> Failure {
        let key = &session.storage_key;
        match self {
            LoadError::Unavailable(err) => Failure::new(
                FailureReason::Unavailable,
                format!("session bundle {key} could not be loaded: {err}"),
            )
            .waiting_on(WaitedOn::Session),
            LoadError::Unusable(err) => Failure::new(
                FailureReason::SessionUnusable,
                format!("session bundle {key} is unusable: {err}"),
            ),
        }
    }
}

/// The session bundles this scraper loaded, by storage key, kept while they fit in a total unpacked
/// size.
#[derive(Clone)]
pub(crate) struct BundleCache {
    bundles: Cache<String, Arc<SessionBundle>>,
}

impl BundleCache {
    /// A cache holding bundles that weigh `bytes` in all, unpacked ([`nr_shared::held::weigh`]).
    pub(crate) fn new(bytes: u64) -> Self {
        Self {
            bundles: weigh::future_cache(bytes),
        }
    }

    /// The bundle under `storage_key`, loaded by `load` when not cached.
    pub(crate) async fn get_or_load<F>(
        &self,
        storage_key: &str,
        load: F,
    ) -> Result<Arc<SessionBundle>, LoadError>
    where
        F: Future<Output = Result<Arc<SessionBundle>, LoadError>>,
    {
        self.bundles
            .try_get_with(storage_key.to_string(), load)
            .await
            .map_err(|err| (*err).clone())
    }

    /// The session is dead (refused, unusable): do not hand it out again.
    pub(crate) async fn forget(&self, storage_key: &str) {
        self.bundles.invalidate(storage_key).await;
    }
}

/// Load a pooled session through the cache.
pub(crate) async fn load_cached(
    cache: &BundleCache,
    worker: &WorkerClient,
    session: &SessionRef,
) -> Result<Arc<SessionBundle>, LoadError> {
    cache
        .get_or_load(&session.storage_key, load(worker, session))
        .await
}

/// Download and unpack a pooled session, at most [`MOST_BYTES`].
pub(crate) async fn load(
    worker: &WorkerClient,
    session: &SessionRef,
) -> Result<Arc<SessionBundle>, LoadError> {
    let resp = worker
        .get_blob(&session.storage_key)
        .await
        .map_err(|e| match e {
            // The worker has no object under the key: the bundle is gone.
            ClientError::Api { status: 404, .. } => LoadError::Unusable("gone from storage".into()),
            e => LoadError::Unavailable(chain(&e).to_string()),
        })?;
    if resp.content_length().is_some_and(|len| len > MOST_BYTES) {
        return Err(LoadError::Unusable(format!(
            "bundle larger than {MOST_BYTES} bytes"
        )));
    }
    let packed = resp
        .bytes()
        .await
        .map_err(|e| LoadError::Unavailable(chain(&e).to_string()))?;
    tokio::task::spawn_blocking(move || SessionBundle::unpack(&packed, MOST_BYTES * 4))
        .await
        .map_err(|e| LoadError::Unavailable(chain(&e).to_string()))?
        .map(Arc::new)
        .map_err(|e| LoadError::Unusable(chain(&e).to_string()))
}

/// Pack a bundle `kind` captured and store it, to be kept `keep_ms`.
pub(crate) async fn store(
    worker: &WorkerClient,
    kind: &ScraperKind,
    keep_ms: u64,
    bundle: SessionBundle,
) -> Result<SessionRef, String> {
    let created_at_ms = bundle.manifest.created_at_ms;
    let packed = tokio::task::spawn_blocking(move || bundle.pack())
        .await
        .map_err(|e| chain(&e).to_string())?
        .map_err(|e| chain(&e).to_string())?;
    let stored = worker
        .put_session(
            &storage::key::session(created_at_ms),
            keep_ms,
            Bytes::from(packed),
        )
        .await
        .map_err(|e| chain(&e).to_string())?;
    Ok(SessionRef {
        storage_key: stored.storage_key,
        scraper: kind.clone(),
        created_at_ms,
        expires_at_ms: stored.expires_at_ms,
        proven: false,
    })
}

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/bundles/mod.rs"]
mod tests;
