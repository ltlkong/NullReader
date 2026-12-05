//! Proxy pool: seeds and their health.

mod checker;
mod round;
mod seed_file;
mod seeds;

use std::path::Path;
use std::sync::Arc;

use nr_shared::bus::{BusError, Heard};
use nr_shared::model::ProxySeed;
use nr_shared::proxy_pool::{ProxyState, ProxyStore, SeedWritten};
use nr_shared::stores::Stores;
use nr_shared::time::Clock;
use tokio_util::sync::CancellationToken;

pub(crate) use seeds::ProxyService;

#[derive(Clone)]
pub(crate) struct ProxyPool {
    store: Arc<dyn ProxyStore>,
    check_url: String,
    /// What a check's time is read by.
    clock: Clock,
}

impl ProxyPool {
    pub(crate) fn new(stores: &Stores, check_url: String) -> Self {
        Self {
            store: stores.proxies(),
            check_url,
            clock: stores.clock(),
        }
    }

    /// Make sure the built-in direct seed exists.
    pub(crate) async fn ensure_local(&self) -> anyhow::Result<()> {
        self.store
            .put_if_absent(&ProxyState::new(ProxySeed::local()))
            .await?;
        Ok(())
    }

    /// Load the seed file at `path` if no worker ever did.
    pub(crate) async fn load_seed_file(&self, path: &Path) -> anyhow::Result<()> {
        seed_file::load(self.store.as_ref(), path, self.clock.now_ms()).await
    }

    /// Hear the seeds written unchecked, each by its id, until `shutdown`.
    pub(crate) fn follow_unchecked(
        &self,
        shutdown: CancellationToken,
        mut on: impl FnMut(String) + Send + 'static,
    ) {
        let hear = Box::new(move |heard| {
            if let Heard::Change(written) = heard
                && let Some(id) = unchecked(written)
            {
                on(id);
            }
        });
        self.store.follow_seeds(shutdown, hear);
    }

    /// Check seed `id` if it is still unchecked.
    pub(crate) async fn check_new(&self, id: &str) -> Result<(), BusError> {
        let Some(state) = self.store.get(id).await? else {
            return Ok(());
        };
        if state.checked_at_ms.is_some() {
            return Ok(());
        }
        let check = checker::probe(&state.seed, &self.check_url).await;
        if let Err(why) = &check {
            tracing::warn!(seed_id = %id, %why, "a new proxy seed's check failed");
        }
        let checked = match self.store.get(id).await? {
            Some(now) if now.seed == state.seed => now.checked(check, self.clock.now_ms()),
            _ => return Ok(()),
        };
        self.store.put(&checked).await?;
        tracing::info!(seed_id = %id, healthy = checked.healthy, "new proxy seed checked");
        Ok(())
    }

    /// Check every seed once, as one round (`round.rs`), and store what each check measured or why
    /// it failed.
    pub(crate) async fn check_all(&self) -> Result<(), BusError> {
        use futures::StreamExt;
        let seeds = self.store.list().await?;
        let total = seeds.len();
        if total == 0 {
            return Ok(());
        }
        let probed: Vec<_> = futures::stream::iter(seeds)
            .map(|state| async move {
                let check = checker::probe(&state.seed, &self.check_url).await;
                (state, check)
            })
            .buffer_unordered(32)
            .collect()
            .await;
        let checked = match round::settle(probed, self.clock.now_ms()) {
            round::Settled::Checked(checked) => checked,
            round::Settled::Unreached(failed) => {
                let why: Vec<String> = failed
                    .iter()
                    .map(|(id, why)| format!("{id}: {why}"))
                    .collect();
                tracing::error!(
                    total,
                    failed = %why.join("; "),
                    "every proxy check of the round failed: the check service was not reached; each seed keeps its health"
                );
                return Ok(());
            }
        };
        for state in &checked {
            if let Some(why) = &state.check_error {
                tracing::warn!(seed_id = %state.seed.id, %why, "proxy check failed");
            }
            self.publish(state).await?;
        }
        let healthy = checked.iter().filter(|s| s.healthy).count();
        tracing::info!(healthy, total, "proxy check round done");
        Ok(())
    }

    /// Store a checked seed, unless it was deleted while it was checked.
    async fn publish(&self, checked: &ProxyState) -> Result<(), BusError> {
        if self.store.get(&checked.seed.id).await?.is_some() {
            self.store.put(checked).await?;
        }
        Ok(())
    }
}

/// The seed a write of the seeds says was written unchecked.
pub(crate) fn unchecked(written: SeedWritten) -> Option<String> {
    match written.state {
        Some(state) if state.checked_at_ms.is_none() => Some(written.id),
        _ => None,
    }
}

/// How often (ms) every seed is checked (an entry of the worker's upkeep,
/// [`crate::services::upkeep`], by one worker of several).
pub(crate) const CHECK_EVERY_MS: u64 = 600_000;

#[cfg(test)]
#[path = "../../../tests/unit/services/proxy_pool/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/live/services/proxy_pool/mod.rs"]
mod live;
