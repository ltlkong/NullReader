//! Read side of the proxy-seed pool ([`crate::proxy_pool`]) for exit choosers.

mod candidate;
pub mod pace;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use std::sync::Arc;

use super::held::{HeldMarks, HeldSeeds};
use super::{ExitAddress, Limits, ProxyState, ProxyStore, SiteTokens, TokenTake};
use crate::config::Section;
use crate::held::budget::SiteHoldings;
use crate::model::{Country, GroupKey, ProxyKind, ProxyRef, ProxySeed, SiteKeys};
use crate::site::is_private_target;
use crate::time::Clock;

pub use candidate::ProxyCandidate;

/// The `proxies` section: how exits are chosen, the same for every service that chooses them.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChoiceConfig {
    /// Uses of one exit's address (a seed's own, a rotating seed's site token:
    /// [`crate::proxy_pool::ExitAddress`]), and of one seed group, against one site a second (the
    /// usage window, [`crate::proxy_pool::USAGE_WINDOW_MS`]) before the addresses under it are
    /// preferred.
    pub site_limit: u64,
    /// Steps running through one exit's address at once, on any site, of any kind, before the
    /// addresses under it are preferred.
    pub seed_limit: u64,
    /// Whether steps to a public host may go out through this machine's own IP (the `local` seed).
    pub use_local: bool,
}

impl ChoiceConfig {
    /// The two limits an exit's address is counted against.
    pub fn limits(&self) -> Limits {
        Limits {
            site: self.site_limit,
            running: self.seed_limit,
        }
    }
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

/// How many of the fastest healthy seeds are considered per choice: the fastest by their speed,
/// the upkeep check's download ([`ProxyState::download_ms`]), a seed whose speed is not measured
/// after every seed measured.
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
pub fn serves<'a>(seeds: impl IntoIterator<Item = &'a ProxyState>, country: Country) -> bool {
    seeds
        .into_iter()
        .filter_map(ProxyState::country)
        .any(|c| c == country)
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

    /// Uses of an exit's address, or a seed group, against one site a second before other
    /// addresses are preferred ([`ChoiceConfig::site_limit`]).
    pub fn limit(&self) -> u64 {
        self.cfg.site_limit
    }

    /// Steps running through an exit's address at once, on any site, before other addresses are
    /// preferred ([`ChoiceConfig::seed_limit`]).
    pub fn seed_limit(&self) -> u64 {
        self.cfg.seed_limit
    }

    /// Told each time the healthy seeds held change from now on.
    pub fn changes(&self) -> tokio::sync::watch::Receiver<()> {
        self.seeds.changes()
    }

    /// The healthy seeds it holds and follows, for a reader that needs them alone (a request's
    /// country): one copy a process.
    pub fn seeds(&self) -> &HeldSeeds {
        &self.seeds
    }

    /// Which seeds may carry traffic to the site at `origin`.
    pub fn exits(&self, origin: &str) -> Exits {
        Exits::to(origin, self.cfg.use_local)
    }

    /// Of `healthy` (as [`ProxyPool::healthy`] reads them), the seeds a route choice reads for a
    /// site of `exits`: of the [`MAX_CANDIDATES`] fastest, the one place they are cut.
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
    ) -> Result<Vec<ProxyCandidate>, crate::stores::BusError> {
        let healthy = self.healthy().await?;
        self.on_site(&healthy, site, now_ms).await
    }

    /// The healthy seeds, fastest first (what [`ProxyPool::serving`] and [`ProxyPool::on_site`]
    /// read).
    ///
    /// # Errors
    /// `BusError` when the seeds are not held and cannot be read from the store.
    pub async fn healthy(&self) -> Result<Arc<Vec<ProxyState>>, crate::stores::BusError> {
        self.seeds.ranked().await
    }

    /// The seeds `healthy` read that serve this site ([`ProxyPool::serving`]), as candidates on it,
    /// each at its pace among every seed of `healthy` ([`pace`]).
    ///
    /// # Errors
    /// `BusError` when the usage, or the marks not held, cannot be read from the store.
    pub async fn on_site(
        &self,
        healthy: &[ProxyState],
        site: &SiteKeys,
        now_ms: u64,
    ) -> Result<Vec<ProxyCandidate>, crate::stores::BusError> {
        let exits = self.exits(&site.origin);
        let median_ms = pace::median_speed_ms(healthy);
        let healthy: Vec<ProxyState> = Self::serving(healthy, exits).cloned().collect();
        let seeds: Vec<&ProxySeed> = healthy.iter().map(|s| &s.seed).collect();
        let groups: Vec<GroupKey> = seeds.iter().map(|s| s.group_key()).collect();
        let marked: Vec<(&str, &GroupKey)> = seeds
            .iter()
            .zip(&groups)
            .map(|(s, g)| (s.id.as_str(), g))
            .collect();
        let (usage, marks) = tokio::join!(
            self.store
                .usage(&seeds, &site.origin, self.cfg.limits(), now_ms),
            self.marks.on_origin(&marked, &site.origin, now_ms),
        );
        let (usage, marks) = (usage?, marks?);
        Ok(healthy
            .into_iter()
            .zip(usage)
            .zip(marks)
            .map(|((state, usage), marks)| ProxyCandidate {
                pace: pace::pace(state.download_ms, median_ms),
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
    pub async fn exists(&self, id: &str) -> Result<bool, crate::stores::BusError> {
        Ok(self.store.get(id).await?.is_some())
    }

    /// The exit a new use of `seed` on the site at `origin` goes out through, a use that must last
    /// until `needs_until_ms` and go out through none of `avoid`: a rotating seed's through a
    /// site's token taken from the store (the one given first that lasts as long and is under both
    /// limits, else a new one; [`ProxyStore::take_token`]); any other seed's through its own
    /// address. Every new use binds a seed so: a user's step and an earn (routes.md, **A site's
    /// token on a rotating seed**).
    ///
    /// # Errors
    /// `BusError` when a rotating seed's token cannot be taken from the store.
    pub async fn bind(
        &self,
        seed: &ProxyCandidate,
        origin: &str,
        needs_until_ms: u64,
        avoid: &[ExitAddress],
        now_ms: u64,
    ) -> Result<ProxyRef, crate::stores::BusError> {
        let token = match seed.state.seed.window_ms() {
            Some(window_ms) => {
                let take = TokenTake {
                    origin,
                    seed: seed.id(),
                    window_ms,
                    needs_until_ms,
                    limits: self.cfg.limits(),
                    avoid,
                };
                Some(self.store.take_token(&take, now_ms).await?)
            }
            None => None,
        };
        Ok(seed.state.exit(token))
    }

    /// The site's tokens now, of every rotating seed ([`ProxyStore::site_tokens`]).
    ///
    /// # Errors
    /// `BusError` when the store cannot be read or what it holds does not decode.
    pub async fn site_tokens(&self, origin: &str) -> Result<SiteTokens, crate::stores::BusError> {
        self.store.site_tokens(origin).await
    }

    /// Count a background step's use of its exit's address against the site.
    ///
    /// # Errors
    /// `BusError` when the store cannot be reached or refuses the write.
    pub async fn record_use(
        &self,
        proxy: &ProxyRef,
        site: &SiteKeys,
        now_ms: u64,
    ) -> Result<(), crate::stores::BusError> {
        self.store
            .record_use(
                &ExitAddress::of(proxy),
                &proxy.group_key(),
                &site.origin,
                now_ms,
            )
            .await
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/proxy_pool/choice/mod.rs"]
mod tests;
