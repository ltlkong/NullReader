//! Read side of the proxy-seed pool ([`crate::proxy_pool`]) for exit choosers.

mod candidate;
mod token;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use std::sync::Arc;

use super::held::{HeldMarks, HeldSeeds};
use super::{ProxyState, ProxyStore};
use crate::config::Section;
use crate::held::budget::SiteHoldings;
use crate::model::{GroupKey, ProxyKind, ProxySeed, SiteKeys};
use crate::site::is_private_target;
use crate::time::Clock;

pub use candidate::ProxyCandidate;
pub use token::token;

/// The `proxies` section: how exits are chosen, the same for every service that chooses them.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChoiceConfig {
    /// Uses of one proxy seed, and of one seed group, against one site a second (the usage window,
    /// [`crate::proxy_pool::USAGE_WINDOW_MS`]) before the seeds under it are preferred.
    pub site_limit: u64,
    /// Steps running through one proxy seed at once, on any site, of any kind, before the seeds
    /// under it are preferred.
    pub seed_limit: u64,
    /// Whether steps to a public host may go out through this machine's own IP (the `local` seed).
    pub use_local: bool,
}

impl Default for ChoiceConfig {
    fn default() -> Self {
        Self {
            site_limit: 2,
            seed_limit: 8,
            use_local: true,
        }
    }
}

/// How many of the fastest healthy seeds are considered per choice.
pub const MAX_CANDIDATES: usize = 50;

/// Which seeds may carry traffic to a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exits {
    /// Only `local`: the host is private or internal.
    Direct,
    /// Every seed.
    Any,
    /// Every seed but `local` (`use_local: false`).
    Proxies,
}

impl Exits {
    /// For the site at `origin` (or any URL on it).
    pub fn to(origin: &str, use_local: bool) -> Self {
        if is_private_target(origin) {
            Exits::Direct
        } else if use_local {
            Exits::Any
        } else {
            Exits::Proxies
        }
    }

    /// Whether a seed of `kind` may carry the traffic.
    pub fn allows(self, kind: ProxyKind) -> bool {
        match self {
            Exits::Direct => kind == ProxyKind::Local,
            Exits::Any => true,
            Exits::Proxies => kind != ProxyKind::Local,
        }
    }
}

impl Section for ChoiceConfig {
    const NAME: &'static str = "proxies";
}

/// Whether an exit serves `country` (ISO code, any case).
pub fn serves<'a>(seeds: impl IntoIterator<Item = &'a ProxyState>, country: &str) -> bool {
    seeds
        .into_iter()
        .filter_map(ProxyState::country)
        .any(|c| c.eq_ignore_ascii_case(country))
}

/// The exits for steps as a chooser reads them.
#[derive(Clone)]
pub struct ProxyPool {
    store: Arc<dyn ProxyStore>,
    seeds: HeldSeeds,
    marks: HeldMarks,
    cfg: ChoiceConfig,
}

impl std::fmt::Debug for ProxyPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProxyPool")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

impl ProxyPool {
    /// The marks are held in what `holdings` gives them; the time is read by `clock`.
    pub fn new(
        store: Arc<dyn ProxyStore>,
        clock: Clock,
        cfg: ChoiceConfig,
        holdings: &SiteHoldings,
    ) -> Self {
        Self {
            seeds: HeldSeeds::new(store.clone()),
            marks: HeldMarks::new(store.clone(), clock, holdings.marks),
            store,
            cfg,
        }
    }

    /// Hold the healthy seeds and the marks in memory, kept by the changes their writers publish,
    /// until `shutdown`.
    pub async fn follow(&self, shutdown: CancellationToken) {
        tokio::join!(
            self.seeds.follow(shutdown.clone()),
            self.marks.follow(shutdown),
        );
    }

    /// Uses of a seed, or a seed group, against one site a second before other seeds are preferred
    /// ([`ChoiceConfig::site_limit`]).
    pub fn limit(&self) -> u64 {
        self.cfg.site_limit
    }

    /// Steps running through a seed at once, on any site, before other seeds are preferred
    /// ([`ChoiceConfig::seed_limit`]).
    pub fn seed_limit(&self) -> u64 {
        self.cfg.seed_limit
    }

    /// Told each time the healthy seeds held change from now on.
    pub fn changes(&self) -> tokio::sync::watch::Receiver<()> {
        self.seeds.changes()
    }

    /// Which seeds may carry traffic to the site at `origin`.
    pub fn exits(&self, origin: &str) -> Exits {
        Exits::to(origin, self.cfg.use_local)
    }

    /// Of `healthy` (as [`ProxyPool::healthy`] reads them), the seeds a route choice reads for a
    /// site of `exits`.
    pub fn serving(healthy: &[ProxyState], exits: Exits) -> impl Iterator<Item = &ProxyState> {
        healthy
            .iter()
            .take(MAX_CANDIDATES)
            .filter(move |s| s.healthy && exits.allows(s.seed.kind))
    }

    /// The fastest healthy seeds that may carry traffic to this site ([`ProxyPool::exits`]) with
    /// their usage and marks on it.
    ///
    /// # Errors
    /// `BusError` when what is not held (the seeds, the marks) or the usage cannot be read from the
    /// store.
    pub async fn candidates(
        &self,
        site: &SiteKeys,
        now_ms: u64,
    ) -> Result<Vec<ProxyCandidate>, crate::bus::BusError> {
        let healthy = self.healthy().await?;
        self.on_site(healthy, site, now_ms).await
    }

    /// The fastest healthy seeds (what [`ProxyPool::on_site`] ranks).
    ///
    /// # Errors
    /// `BusError` when the seeds are not held and cannot be read from the store.
    pub async fn healthy(&self) -> Result<Vec<ProxyState>, crate::bus::BusError> {
        self.seeds.fastest(MAX_CANDIDATES).await
    }

    /// The seeds `healthy` read that may carry traffic to this site, as candidates on it.
    ///
    /// # Errors
    /// `BusError` when the usage, or the marks not held, cannot be read from the store.
    pub async fn on_site(
        &self,
        mut healthy: Vec<ProxyState>,
        site: &SiteKeys,
        now_ms: u64,
    ) -> Result<Vec<ProxyCandidate>, crate::bus::BusError> {
        let exits = self.exits(&site.origin);
        healthy.retain(|s| exits.allows(s.seed.kind));
        let seeds: Vec<&ProxySeed> = healthy.iter().map(|s| &s.seed).collect();
        let groups: Vec<GroupKey> = seeds.iter().map(|s| s.group_key()).collect();
        let marked: Vec<(&str, &GroupKey)> = seeds
            .iter()
            .zip(&groups)
            .map(|(s, g)| (s.id.as_str(), g))
            .collect();
        let (usage, marks) = tokio::join!(
            self.store.usage(&seeds, &site.origin, now_ms),
            self.marks.on_origin(&marked, &site.origin, now_ms),
        );
        let (usage, marks) = (usage?, marks?);
        Ok(healthy
            .into_iter()
            .zip(usage)
            .zip(marks)
            // One turned unhealthy between the ranking and the read is no candidate.
            .filter(|((state, _), _)| state.healthy)
            .map(|((state, usage), marks)| ProxyCandidate {
                state,
                usage,
                marks,
            })
            .collect())
    }

    /// Whether the seed still exists (healthy or not).
    ///
    /// # Errors
    /// `BusError` when the store cannot be reached or the seed's state does not decode.
    pub async fn exists(&self, id: &str) -> Result<bool, crate::bus::BusError> {
        Ok(self.store.get(id).await?.is_some())
    }

    /// Count a background step's use of a seed against the site.
    ///
    /// # Errors
    /// `BusError` when the store cannot be reached or refuses the write.
    pub async fn record_use(
        &self,
        proxy: &crate::model::ProxyRef,
        site: &SiteKeys,
        now_ms: u64,
    ) -> Result<(), crate::bus::BusError> {
        self.store
            .record_use(&proxy.id, &proxy.group_key(), &site.origin, now_ms)
            .await
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/proxy_pool/choice/mod.rs"]
mod tests;
