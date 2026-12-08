//! A healthy seed as a candidate exit for a site, with what a choice of an exit ranks it by.

use crate::model::{Country, GroupKey, ProxyKind};
use crate::proxy_pool::{ExitAddress, ProxyState, SeedUsage, SiteMarks};

/// A healthy seed the route choice may send a step through on a site.
#[derive(Debug, Clone, PartialEq)]
pub struct ProxyCandidate {
    /// The seed and what its checks last measured.
    pub state: ProxyState,
    /// The use of the address a new use of it on the site takes, on the site and on any site
    /// ([`crate::proxy_pool::ProxyStore::usage`]).
    pub usage: SeedUsage,
    /// The marks that hold for it on the site.
    pub marks: SiteMarks,
    /// Its pace: its speed over the median of the healthy seeds' ([`super::pace`]; 1 while its
    /// speed is not measured).
    pub pace: f64,
}

impl ProxyCandidate {
    /// The seed's id.
    pub fn id(&self) -> &str {
        &self.state.seed.id
    }

    /// The seed's kind: local, isp or rotating.
    pub fn kind(&self) -> ProxyKind {
        self.state.seed.kind
    }

    /// The group it is counted and left out with ([`GroupKey::of`]).
    pub fn group_key(&self) -> GroupKey {
        self.state.seed.group_key()
    }

    /// Its speed: how long its last successful check took to download the check's body (ms);
    /// none while not measured.
    pub fn download_ms(&self) -> Option<u64> {
        self.state.download_ms
    }

    /// The country it exits in, as its check measured it ([`ProxyState::country`]).
    pub fn country(&self) -> Option<Country> {
        self.state.country()
    }

    /// Its address used up to `limit` on the site in the window, alone or with its group.
    pub fn over_limit(&self, limit: u64) -> bool {
        self.usage.used >= limit || self.usage.group_used >= limit
    }

    /// `seed_limit` steps or more run through its address now
    /// ([`super::ChoiceConfig::seed_limit`]).
    pub fn at_seed_limit(&self, seed_limit: u64) -> bool {
        self.usage.running >= seed_limit
    }

    /// Whether a new use of it on the site can go out through an address `taken` does not hold:
    /// its own address ([`ExitAddress::own`]) when `taken` does not hold it; a rotating seed's
    /// always, as the site's token its use takes is never one dropped nor one it is told to avoid
    /// (a new one is given when none is left; [`super::ProxyPool::bind`]).
    pub fn apart_from(&self, taken: impl Fn(&ExitAddress) -> bool) -> bool {
        ExitAddress::own(&self.state.seed).is_none_or(|own| !taken(&own))
    }

    /// What it costs to go out through it ([`ProxyKind::cost`]).
    pub fn cost(&self) -> u8 {
        self.kind().cost()
    }

    /// When it was last given a step, on any site (0: never).
    pub fn last_used_ms(&self) -> u64 {
        self.usage.last_used_at_ms.unwrap_or(0)
    }

    /// The start of its healthy streak, an unknown one last: the longer streak sorts first.
    pub fn streak(&self) -> u64 {
        self.state.up_at_ms.filter(|&ms| ms > 0).unwrap_or(u64::MAX)
    }
}
