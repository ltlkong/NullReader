//! Marks on proxy seeds: what finished steps say about a seed for a while.

use serde::{Deserialize, Serialize};

#[cfg(feature = "server")]
use crate::held::Weigh;
#[cfg(feature = "server")]
use crate::model::StepRecord;
#[cfg(feature = "server")]
use crate::tasks::ends::{self, Mark};

/// How long a seed whose proxy itself could not be used is down.
pub const DOWN_MS: u64 = 30_000;
/// How long a group whose proxy refused the way to a site is left out there, unless a step through
/// one of its seeds gets a reply from the site first ([`StepMark::replied`]).
pub const LEFT_OUT_MS: u64 = 2 * 3_600_000;
/// First slowing of a seed on a site that said nothing about how long, and first mark of a seed whose
/// proxy held a step up (2026-12-07: as a slowing, 1 s doubling to a minute).
pub const FIRST_SLOW_MS: u64 = 1_000;
/// Longest slowing, the site's own `Retry-After` included, and longest mark of a seed held up.
pub const MOST_SLOW_MS: u64 = 60_000;
/// How long past its end a slowing (or a seed held up) is remembered, for the next to double it.
pub const SLOW_REMEMBERED_MS: u64 = 600_000;
/// First mark of a seed whose address a site denied: a minute.
pub const FIRST_REFUSED_MS: u64 = 60_000;
/// Longest mark of a seed whose address a site denied: a day.
pub const MOST_REFUSED_MS: u64 = 24 * 3_600_000;
/// How long past its end a refusal's mark is remembered, for the next refusal to double it: a day.
pub const REFUSED_REMEMBERED_MS: u64 = 24 * 3_600_000;

/// The length of a mark that doubles (a slowing, a refusal): what the site said, else twice its
/// last length while that is remembered, else the first; never longer than the longest (but the
/// first), never less than 1 ms. The one rule: the Valkey store's script
/// (`proxy_mark_doubling.lua`) is written to it and the in-memory store calls it.
pub fn doubled_ms(said_ms: Option<u64>, last_ms: Option<u64>, first_ms: u64, most_ms: u64) -> u64 {
    let ms = match (said_ms, last_ms) {
        (Some(said), _) => said.min(most_ms),
        (None, Some(last)) => last.saturating_mul(2).min(most_ms),
        (None, None) => first_ms,
    };
    ms.max(1)
}

/// Whether a mark that doubles outlives a step that passed, started at `started_at_ms`: only one
/// still on (it ends at `ends_at_ms`) and set after the step started (its end less its length,
/// `last_ms`, as remembered). The one rule of `proxy_marks_forget.lua` and the in-memory store.
pub fn outlives_pass(ends_at_ms: Option<u64>, last_ms: Option<u64>, started_at_ms: u64) -> bool {
    matches!((ends_at_ms, last_ms), (Some(ends), Some(last)) if ends.saturating_sub(last) > started_at_ms)
}

/// What a finished step marks on the seed it went through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepMark {
    /// The site rate-limited it: slow the seed there.
    Slow {
        /// The site's `Retry-After`, when the step reported one.
        retry_after_ms: Option<u64>,
    },
    /// The site denied the address through it: mark the seed refused there. A visitor refused is
    /// its kind's and marks nothing (owner, 2026-12-08).
    Refused,
    /// The proxy refused, by its own word, to open the way to the site: leave the seed's group out
    /// there.
    LeaveOutGroup,
    /// The proxy itself could not be used: the seed is down on every site.
    Down,
    /// The proxy held the step up on the way to the site (`ends::Mark::HeldUp`): the seed goes
    /// behind the others on every site. A pass does not forget it: its proxy's hangs come and go.
    HeldUp,
    /// The step got through: forget the seed's slowing and its refusal on the site, each unless it
    /// was set after `started_at_ms`.
    Passed {
        /// When the step started (unix ms).
        started_at_ms: u64,
    },
    /// The site replied, and the step leaves no other mark.
    Replied,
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
        match ends::exit_mark(failure, record.late.as_ref()) {
            Some(Mark::Slowed) => Some(StepMark::Slow {
                // A wait of no time is no word on the wait.
                retry_after_ms: failure.retry_after_ms.filter(|ms| *ms > 0),
            }),
            Some(Mark::Refused) => Some(StepMark::Refused),
            Some(Mark::LeftOut) => Some(StepMark::LeaveOutGroup),
            Some(Mark::Down) => Some(StepMark::Down),
            Some(Mark::HeldUp) => Some(StepMark::HeldUp),
            None => record.http_status.map(|_| StepMark::Replied),
        }
    }

    /// The step got a reply from the site through the seed, whatever the reply was: the seed's
    /// group's proxy opened the way there, so the group is no longer left out on the site
    /// (2026-12-07: one tunnel its proxy did not open left the whole group out for 2 h). A
    /// pass, a rate limit and a refusal of the address are the site's replies.
    pub fn replied(&self) -> bool {
        matches!(
            self,
            StepMark::Slow { .. } | StepMark::Refused | StepMark::Passed { .. } | StepMark::Replied
        )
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
    /// The site denied its address there.
    pub refused: bool,
    /// Its proxy held a step up on the way to a site, any site.
    pub held_up: bool,
}

impl SiteMarks {
    /// It goes behind the seeds without these marks on the site, and is still used when nothing
    /// else serves.
    pub fn behind(&self) -> bool {
        self.slowed || self.refused || self.held_up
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
    /// Its proxy held a step up on the way to a site: behind the other seeds on every site until
    /// then (unix milliseconds).
    #[serde(rename = "held_up_until_ms")]
    pub held_up_ends_at_ms: Option<u64>,
    /// Sites whose rate limit slows it.
    pub slowed: Vec<SiteMark>,
    /// Sites that denied its address.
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
    /// The seeds held up, on every site.
    HeldUp,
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
            MarkSet::Down | MarkSet::HeldUp => 0,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/proxy_pool/marks.rs"]
mod tests;
