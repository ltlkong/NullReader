//! A healthy seed as a candidate exit for a site, with what a choice of an exit ranks it by.

use crate::model::{ExitBinding, GroupKey, ProxyKind};
use crate::proxy_pool::{ProxyState, SeedUsage, SiteMarks};

/// A healthy seed the route choice may send a step through on a site.
#[derive(Debug, Clone, PartialEq)]
pub struct ProxyCandidate {
    /// The seed and what its checks last measured.
    pub state: ProxyState,
    /// Its use on the site and on any site.
    pub usage: SeedUsage,
    /// The marks that hold for it on the site.
    pub marks: SiteMarks,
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

    /// The seed's group, as the operator set it.
    pub fn group(&self) -> Option<&str> {
        self.state.seed.group.as_deref()
    }

    /// The group it is counted and left out with ([`GroupKey::of`]).
    pub fn group_key(&self) -> GroupKey {
        self.state.seed.group_key()
    }

    /// Latency of its last successful check (ms; very large when none was measured).
    pub fn speed_ms(&self) -> u64 {
        self.state.speed_ms.unwrap_or(u64::MAX / 2)
    }

    /// The country it exits in, as its check measured it ([`ProxyState::country`]).
    pub fn country(&self) -> Option<&str> {
        self.state.country()
    }

    /// The connection for one step, in use from `now_ms`.
    pub fn bind(&self, token: &str, now_ms: u64) -> ExitBinding {
        ExitBinding {
            proxy: self.state.exit(token),
            bound_at_ms: now_ms,
        }
    }

    /// Used up to `limit` on the site in the window, alone or with its group.
    pub fn over_limit(&self, limit: u64) -> bool {
        self.usage.used >= limit || self.usage.group_used >= limit
    }

    /// `seed_limit` steps or more run through it now ([`super::ChoiceConfig::seed_limit`]).
    pub fn at_seed_limit(&self, seed_limit: u64) -> bool {
        self.usage.running >= seed_limit
    }

    /// Any mark holds for it on the site.
    pub fn marked(&self) -> bool {
        self.marks != SiteMarks::default()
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
