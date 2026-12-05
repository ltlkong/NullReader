//! Marks on proxy seeds: what finished steps say about a seed for a while.

use serde::{Deserialize, Serialize};

#[cfg(feature = "server")]
use crate::held::Weigh;
#[cfg(feature = "server")]
use crate::model::{Refusal, StepRecord};
#[cfg(feature = "server")]
use crate::tasks::ends::{self, Mark};

/// How long a seed whose proxy itself could not be used is down.
pub const DOWN_MS: u64 = 30_000;
/// How long a group whose proxy refused the way to a site is left out there.
pub const LEFT_OUT_MS: u64 = 2 * 3_600_000;
/// First slowing of a seed on a site that said nothing about how long.
pub const FIRST_SLOW_MS: u64 = 1_000;
/// Longest slowing, the site's own `Retry-After` included.
pub const MOST_SLOW_MS: u64 = 60_000;
/// How long past its end a slowing is remembered, for the next rate limit to double it.
pub const SLOW_REMEMBERED_MS: u64 = 600_000;
/// First mark of a seed a site refused, blaming the exit: a minute.
pub const FIRST_REFUSED_MS: u64 = 60_000;
/// Longest mark of a seed a site refused: a day.
pub const MOST_REFUSED_MS: u64 = 24 * 3_600_000;
/// How long past its end a refusal's mark is remembered, for the next refusal to double it: a day.
pub const REFUSED_REMEMBERED_MS: u64 = 24 * 3_600_000;

/// What a finished step marks on the seed it went through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepMark {
    /// The site rate-limited it: slow the seed there.
    Slow {
        /// The site's `Retry-After`, when the step reported one.
        retry_after_ms: Option<u64>,
    },
    /// The site refused its address: mark the seed refused there.
    Refused,
    /// The proxy answered but did not open the way to the site: leave the seed's group out there.
    LeaveOutGroup,
    /// The proxy itself could not be used: the seed is down on every site.
    Down,
    /// The step got through: forget the seed's slowing and its refusal on the site, each unless it
    /// was set after `started_at_ms`.
    Passed {
        /// When the step started (unix ms).
        started_at_ms: u64,
    },
}

impl StepMark {
    /// The mark a step's record leaves, if any.
    #[cfg(feature = "server")]
    pub fn of(record: &StepRecord, now_ms: u64) -> Option<Self> {
        let Some(failure) = &record.failure else {
            return Some(StepMark::Passed {
                started_at_ms: now_ms.saturating_sub(record.timings.total_ms),
            });
        };
        let row = ends::of(failure);
        if row.refused == Some(Refusal::Address) {
            return Some(StepMark::Refused);
        }
        Some(match row.marks? {
            Mark::Slowed => StepMark::Slow {
                // A wait of no time is no word on the wait.
                retry_after_ms: failure.retry_after_ms.filter(|ms| *ms > 0),
            },
            Mark::LeftOut => StepMark::LeaveOutGroup,
            Mark::Down => StepMark::Down,
        })
    }
}

/// The marks that hold for one seed on one site, as the planner ranks by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SiteMarks {
    /// Its group is left out on the site.
    pub left_out: bool,
    /// It is down everywhere.
    pub down: bool,
    /// The site's rate limit slows it there.
    pub slowed: bool,
    /// The site refused it there, blaming the exit.
    pub refused: bool,
}

impl SiteMarks {
    /// It goes behind the seeds without these marks on the site, and is still used when nothing
    /// else serves.
    pub fn behind(&self) -> bool {
        self.slowed || self.refused
    }
}

/// A mark that holds on one site, until when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SiteMark {
    /// The site's origin.
    #[serde(rename = "site")]
    pub origin: String,
    /// When the mark ends (unix milliseconds).
    #[serde(rename = "until_ms")]
    pub ends_at_ms: u64,
}

/// Every mark on a seed now, as the proxy API shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SeedMarks {
    /// Its proxy itself could not be used: down on every site until then (unix milliseconds).
    #[serde(rename = "down_until_ms")]
    pub down_ends_at_ms: Option<u64>,
    /// Sites whose rate limit slows it.
    pub slowed: Vec<SiteMark>,
    /// Sites that refused it, blaming the exit.
    pub refused: Vec<SiteMark>,
    /// Sites its group is left out on, its proxy having refused the way to them.
    pub left_out: Vec<SiteMark>,
}

/// A set of marks, its fields the seeds (or groups) marked, each with when its mark ends.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MarkSet {
    /// The groups left out on a site (origin).
    LeftOut(String),
    /// The seeds down, on every site.
    Down,
    /// The seeds slowed on a site (origin).
    Slowed(String),
    /// The seeds a site (origin) refused.
    Refused(String),
}

#[cfg(feature = "server")]
impl Weigh for MarkSet {
    fn heap(&self) -> usize {
        match self {
            MarkSet::LeftOut(origin) | MarkSet::Slowed(origin) | MarkSet::Refused(origin) => {
                origin.heap()
            }
            MarkSet::Down => 0,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/proxy_pool/marks.rs"]
mod tests;
