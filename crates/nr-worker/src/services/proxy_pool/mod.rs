//! Proxy pool: seeds and their health.

mod checker;
mod seed_file;
mod seeds;

use std::path::Path;
use std::sync::Arc;

use nr_shared::machine::Capacity;
use nr_shared::model::ProxySeed;
use nr_shared::proxy_pool::{Probe, ProxyState, ProxyStore, SeedWritten};
use nr_shared::stores::{BusError, Heard, Stores};
use nr_shared::time::Clock;
use tokio_util::sync::CancellationToken;

pub(crate) use seeds::ProxyService;

#[derive(Clone)]
pub(crate) struct ProxyPool {
    store: Arc<dyn ProxyStore>,
    /// What a check asks for its small reply (`worker.proxy_check_url`).
    check_url: String,
    /// What a check downloads, its time the exit's speed (`worker.proxy_speed_url`).
    speed_url: String,
    /// The checks run at once: each in a place of it.
    checks: Capacity,
    /// What a check's time is read by.
    clock: Clock,
}

impl ProxyPool {
    pub(crate) fn new(
        stores: &Stores,
        check_url: String,
        speed_url: String,
        checks: Capacity,
    ) -> Self {
        Self {
            store: stores.proxies(),
            check_url,
            speed_url,
            checks,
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

    /// Hear the seeds written unchecked until `shutdown`: each as it is written, and that the
    /// subscription is in place (`Unchecked::Subscribed`), when what was written before it, or
    /// while it was lost, was heard by none.
    pub(crate) fn follow_unchecked(
        &self,
        shutdown: CancellationToken,
        mut on: impl FnMut(Unchecked) + Send + 'static,
    ) {
        let hear = Box::new(move |heard| {
            if let Some(heard) = unchecked_heard(heard) {
                on(heard);
            }
        });
        self.store.follow_seeds(shutdown, hear);
    }

    /// The ids of the seeds stored unchecked now.
    pub(crate) async fn unchecked_now(&self) -> Result<Vec<String>, BusError> {
        Ok(unchecked_of(self.store.list().await?))
    }

    /// Check seed `id` if it is still unchecked.
    pub(crate) async fn check_new(&self, id: &str) -> Result<(), BusError> {
        let Some(state) = self.store.get(id).await? else {
            return Ok(());
        };
        if state.checked_at_ms.is_some() {
            return Ok(());
        }
        let check = self.probe(&state.seed).await;
        if let Err(why) = &check {
            tracing::warn!(seed_id = %id, %why, "a new proxy seed's check failed");
        }
        let checked = self
            .store
            .checked(&state.seed, check, self.clock.now_ms())
            .await?;
        if let Some(checked) = checked {
            tracing::info!(seed_id = %id, healthy = checked.healthy, "new proxy seed checked");
        } else {
            tracing::debug!(seed_id = %id, "{WRITTEN_MEANWHILE}");
        }
        Ok(())
    }

    /// Check `seed` in a place of the checks ([`checker::probe`]), its session's token a new id.
    async fn probe(&self, seed: &ProxySeed) -> Result<Probe, String> {
        let _checking = self.checks.place().await;
        let token = self.clock.new_id();
        self.checks
            .instrument(checker::probe(
                seed,
                &self.check_url,
                &self.speed_url,
                token,
            ))
            .await
    }

    /// Check every seed once, as one round (`settle`), and fold what each check measured, or why
    /// it failed, into the seed as stored now.
    pub(crate) async fn check_all(&self) -> Result<(), BusError> {
        let seeds = self.store.list().await?;
        let total = seeds.len();
        if total == 0 {
            return Ok(());
        }
        let probed = futures::future::join_all(seeds.into_iter().map(|state| async move {
            let check = self.probe(&state.seed).await;
            (state.seed, check)
        }))
        .await;
        let probed = match settle(probed) {
            Settled::Checked(probed) => probed,
            Settled::Unreached(failed) => {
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
        let now_ms = self.clock.now_ms();
        let mut healthy = 0;
        for (seed, check) in probed {
            if let Err(why) = &check {
                tracing::warn!(seed_id = %seed.id, %why, "proxy check failed");
            }
            if let Some(checked) = self.store.checked(&seed, check, now_ms).await? {
                healthy += usize::from(checked.healthy);
            } else {
                tracing::debug!(seed_id = %seed.id, "{WRITTEN_MEANWHILE}");
            }
        }
        tracing::info!(healthy, total, "proxy check round done");
        Ok(())
    }
}

// ---- a check round: every seed checked together

/// Each seed probed with what its check measured, or why it failed.
type Probed = Vec<(ProxySeed, Result<Probe, String>)>;

/// What a round's checks come to.
#[derive(Debug, PartialEq)]
enum Settled {
    /// The checks to keep: each seed probed with what its check measured, or why it failed.
    Checked(Probed),
    /// Every check failed: each seed's id and why its check failed.
    Unreached(Vec<(String, String)>),
}

/// What `probed` comes to: the checks to keep, unless every one failed.
fn settle(probed: Probed) -> Settled {
    if !probed.iter().any(|(_, check)| check.is_ok()) {
        return Settled::Unreached(
            probed
                .into_iter()
                .filter_map(|(seed, check)| Some((seed.id, check.err()?)))
                .collect(),
        );
    }
    Settled::Checked(probed)
}

/// Why a check is not kept: the seed was deleted, redefined or written while it was checked.
const WRITTEN_MEANWHILE: &str = "proxy seed deleted or written while it was checked: what was written stands, the check is not kept";

/// What a follower of the seeds written unchecked hears ([`ProxyPool::follow_unchecked`]).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unchecked {
    /// The seed of this id was written unchecked.
    Written(String),
    /// The subscription is in place, the first time or again: the seeds stored unchecked now are
    /// read afresh ([`ProxyPool::unchecked_now`]), since those written before it were heard by
    /// none (the seed file a worker loads as it starts).
    Subscribed,
}

/// What a write of the seeds, or the subscription's state, says to a follower of the seeds
/// written unchecked; none for a write of a seed checked or deleted, or a subscription lost.
fn unchecked_heard(heard: Heard<SeedWritten>) -> Option<Unchecked> {
    match heard {
        Heard::Change(written) => unchecked(written).map(Unchecked::Written),
        Heard::Subscribed => Some(Unchecked::Subscribed),
        Heard::Lost => None,
    }
}

/// The seed a write of the seeds says was written unchecked.
pub(crate) fn unchecked(written: SeedWritten) -> Option<String> {
    match written.state {
        Some(state) if state.checked_at_ms.is_none() => Some(written.id),
        _ => None,
    }
}

/// The ids of `states` never checked.
fn unchecked_of(states: Vec<ProxyState>) -> Vec<String> {
    states
        .into_iter()
        .filter(|state| state.checked_at_ms.is_none())
        .map(|state| state.seed.id)
        .collect()
}

/// How often (ms) every seed is checked (an entry of the worker's upkeep,
/// [`crate::services::upkeep`], by one worker of several): every 30 minutes (owner, 2026-12-08).
pub(crate) const CHECK_EVERY_MS: u64 = 1_800_000;

#[cfg(test)]
#[path = "../../../tests/unit/services/proxy_pool/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/live/services/proxy_pool/mod.rs"]
mod live;
