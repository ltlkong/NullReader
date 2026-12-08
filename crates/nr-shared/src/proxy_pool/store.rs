//! Where the proxy pool's state is kept ([`ProxyStore`]), and what its followers hear of each
//! write.

use std::collections::HashMap;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::{
    ExitAddress, Limits, MarkSet, Probe, ProxyState, SeedMarks, SiteTokens, TokenDrop, TokenTake,
};
use crate::model::{GroupKey, ProxyRef, ProxySeed, ScraperKind, SiteToken};
use crate::stores::{BusError, Hear};

/// Length of the per-site usage windows: a second.
pub const USAGE_WINDOW_MS: u64 = 1000;

/// The number of the usage window `now_ms` (unix ms) falls in.
pub fn usage_window(now_ms: u64) -> u64 {
    now_ms / USAGE_WINDOW_MS
}

/// A write of a seed, as its followers hear it: its whole state, or `None`: the seed was deleted.
#[derive(Debug, Clone, PartialEq)]
pub struct SeedWritten {
    /// The seed's id.
    pub id: String,
    /// Its whole state as written; `None`: it was deleted.
    pub state: Option<Box<ProxyState>>,
}

/// A change of the marks, as their followers hear it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkChange {
    /// A mark set on `field` of `set`, ending at `ends_at_ms`.
    Set {
        /// The set the mark is in.
        set: MarkSet,
        /// The seed or group it is on.
        field: String,
        /// When it ends (unix ms).
        ends_at_ms: u64,
    },
    /// A mark removed.
    Removed {
        /// The set the mark was in.
        set: MarkSet,
        /// The seed or group it was on.
        field: String,
    },
}

/// A site's binding written for a kind, as its followers hear it, with the ms it is kept (`None`:
/// no end).
#[derive(Debug, Clone, PartialEq)]
pub struct ExitBound {
    /// The scraper kind's name.
    pub scraper: String,
    /// The site's origin.
    pub origin: String,
    /// The binding with the ms it is kept; `None`: it is gone.
    pub kept: Option<Box<(ProxyRef, Option<u64>)>>,
}

/// Where the proxy pool's state is kept.
#[async_trait]
pub trait ProxyStore: Send + Sync + 'static {
    /// A seed's state, if the seed exists.
    async fn get(&self, id: &str) -> Result<Option<ProxyState>, BusError>;

    /// Every seed, sorted by id.
    async fn list(&self) -> Result<Vec<ProxyState>, BusError>;

    /// Store a seed's state and keep the healthy ranking in step with it; said to the seeds'
    /// followers.
    async fn put(&self, state: &ProxyState) -> Result<(), BusError>;

    /// Fold a health check of `probed` (the seed as it was defined when checked) into the seed's
    /// state as stored now ([`ProxyState::checked`]), written as [`ProxyStore::put`] writes it.
    /// The state written; none when the seed was deleted or redefined since, or written meanwhile
    /// (what was written stands).
    async fn checked(
        &self,
        probed: &ProxySeed,
        check: Result<Probe, String>,
        now_ms: u64,
    ) -> Result<Option<ProxyState>, BusError>;

    /// Add a seed only if no seed has that id; true if it was added.
    async fn put_if_absent(&self, state: &ProxyState) -> Result<bool, BusError>;

    /// Whether the seed file was loaded (by any worker, ever).
    async fn seed_file_loaded(&self) -> Result<bool, BusError>;

    /// Store the seed file's `seeds` unchecked, unless a seed file was loaded before, a seed whose
    /// id is already stored kept as stored.
    async fn load_seed_file(
        &self,
        seeds: &[ProxySeed],
        now_ms: u64,
    ) -> Result<Option<Vec<String>>, BusError>;

    /// Remove a seed everywhere, with its use time and its own marks; true if it existed. Only what
    /// was removed is said to the followers.
    async fn delete(&self, id: &str) -> Result<bool, BusError>;

    /// Every healthy seed, fastest first.
    async fn healthy(&self) -> Result<Vec<ProxyState>, BusError>;

    /// Count one use of an exit's address against a site (its origin) in the current window, and
    /// of its seed's group when the operator named one ([`GroupKey::named`]), and note it as the
    /// seed's last use.
    async fn record_use(
        &self,
        address: &ExitAddress,
        group: &GroupKey,
        origin: &str,
        now_ms: u64,
    ) -> Result<(), BusError>;

    /// How the address a new use of each seed on a site (its origin) takes is used, in the order
    /// given: a seed's own address ([`ExitAddress::own`]); a rotating seed's, the site's token a
    /// take would give now under `limits` ([`ProxyStore::take_token`]), a new one unused. Its uses
    /// against the site in the current window, its group's, how many steps run through it now, on
    /// any site, and when its seed was last used, on any site.
    async fn usage(
        &self,
        seeds: &[&ProxySeed],
        origin: &str,
        limits: Limits,
        now_ms: u64,
    ) -> Result<Vec<SeedUsage>, BusError>;

    /// Slow a seed on a site (`marks`).
    async fn slow(
        &self,
        id: &str,
        origin: &str,
        retry_after_ms: Option<u64>,
        now_ms: u64,
    ) -> Result<u64, BusError>;

    /// Mark a seed refused on a site (`marks`), unless it is a rotating seed as stored.
    async fn refuse(&self, id: &str, origin: &str, now_ms: u64) -> Result<u64, BusError>;

    /// The site's token of a rotating seed a new use takes (`tokens`), in one write: of the site's
    /// tokens of the seed whose window (from its giving) lasts until the use needs it and that it
    /// need not avoid, the one given first among those under both limits, each counted as its own
    /// address; else a new one given at `now_ms`, added to the site's.
    async fn take_token(&self, take: &TokenTake<'_>, now_ms: u64) -> Result<SiteToken, BusError>;

    /// Drop a site's token alone, the site's others staying; whether it was the site's.
    async fn drop_token(&self, drop: &TokenDrop) -> Result<bool, BusError>;

    /// The tokens given on a site whose window has not ended, each as its address.
    async fn site_tokens(&self, origin: &str) -> Result<SiteTokens, BusError>;

    /// Mark a seed held up on every site (`marks`): its proxy held a step up on the way to a site.
    async fn held_up(&self, id: &str, now_ms: u64) -> Result<u64, BusError>;

    /// A step through the seed that started at `started_at_ms` got through on the site.
    async fn passed(&self, id: &str, origin: &str, started_at_ms: u64) -> Result<bool, BusError>;

    /// Mark a seed down on every site for [`DOWN_MS`](super::DOWN_MS).
    async fn down(&self, id: &str, now_ms: u64) -> Result<(), BusError>;

    /// Leave a group out on a site for [`LEFT_OUT_MS`](super::LEFT_OUT_MS).
    async fn leave_out(&self, group: &GroupKey, origin: &str, now_ms: u64) -> Result<(), BusError>;

    /// A step through a seed of `group` got a reply from the site ([`StepMark::replied`]): the
    /// group is left out there no longer. Whether it was left out.
    ///
    /// [`StepMark::replied`]: super::StepMark::replied
    async fn forget_left_out(&self, group: &GroupKey, origin: &str) -> Result<bool, BusError>;

    /// Sets of marks as they are now, in the order given: field -> when its mark ends (unix ms).
    async fn marks(&self, sets: &[MarkSet]) -> Result<Vec<HashMap<String, u64>>, BusError>;

    /// Every mark on each seed (id, group key) now, in the order given.
    async fn marks_of_seeds(
        &self,
        seeds: &[(&str, &GroupKey)],
        now_ms: u64,
    ) -> Result<Vec<SeedMarks>, BusError>;

    /// The exit a kind's recent success on an origin went through, with the ms it is kept (`None`:
    /// no end).
    async fn origin_exit(
        &self,
        kind: &ScraperKind,
        origin: &str,
    ) -> Result<Option<(ProxyRef, Option<u64>)>, BusError>;

    /// Keep `binding` as the exit of a kind on an origin for `ttl_ms`; said to the exits'
    /// followers.
    async fn bind_origin(
        &self,
        kind: &ScraperKind,
        origin: &str,
        binding: &ProxyRef,
        ttl_ms: u64,
    ) -> Result<(), BusError>;

    /// Tell `hear` every write of a seed, in order, until `shutdown`.
    fn follow_seeds(&self, shutdown: CancellationToken, hear: Hear<SeedWritten>);

    /// As [`ProxyStore::follow_seeds`], for the marks.
    fn follow_marks(&self, shutdown: CancellationToken, hear: Hear<MarkChange>);

    /// As [`ProxyStore::follow_seeds`], for the recent exits.
    fn follow_exits(&self, shutdown: CancellationToken, hear: Hear<ExitBound>);
}

/// How a seed has been used: the address a new use of it takes ([`ProxyStore::usage`]), counted
/// against the two limits, its group, and the seed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeedUsage {
    /// Uses of the address against the site in the current window.
    pub used: u64,
    /// Uses of its group against the site in the current window: of every address of the group's
    /// seeds when the operator named it, else the address's.
    pub group_used: u64,
    /// When the seed was last given a step, on any site (unix ms).
    pub last_used_at_ms: Option<u64>,
    /// The steps running through the address now, on any site, of any kind.
    pub running: u64,
}

/// The speed a healthy seed is ranked by, the fastest first: its download's time
/// ([`ProxyState::download_ms`]); one whose speed is not measured after every seed measured. None:
/// the seed is not healthy, so not ranked.
pub(crate) fn ranked_speed(state: &ProxyState) -> Option<u64> {
    state
        .healthy
        .then(|| state.download_ms.unwrap_or(u64::MAX))
}
