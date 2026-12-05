//! The bytes a process gives what it holds of each site.

use std::fmt;

use crate::machine::Bytes;

/// The bytes of each holding of what is read of a site to plan for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteHoldings {
    /// The session pool's sessions, per site key ([`crate::sessions`]).
    pub sessions: u64,
    /// Where the next request for a site starts among its sessions.
    pub turns: u64,
    /// What was learned of a site, by level ([`crate::learning`]).
    pub learned: u64,
    /// The marks on seeds for a site ([`crate::proxy_pool`]).
    pub marks: u64,
    /// The exits recently used on an origin, per kind ([`crate::proxy_pool::HeldExits`]).
    pub exits: u64,
}

/// The parts of [`SiteHoldings`], in proportion to what one site weighs in each.
const PARTS: SiteHoldings = SiteHoldings {
    sessions: 25,
    turns: 4,
    learned: 43,
    marks: 12,
    exits: 16,
};

impl SiteHoldings {
    /// Nothing held: for a process that only writes what others hold.
    pub const NONE: Self = Self {
        sessions: 0,
        turns: 0,
        learned: 0,
        marks: 0,
        exits: 0,
    };

    /// `bytes` divided among the holdings in proportion to what a site weighs in each (`PARTS`).
    pub const fn of(bytes: u64) -> Self {
        divided(bytes, PARTS)
    }

    /// `bytes` divided as [`Self::of`] among what a planner holds.
    pub const fn planning(bytes: u64) -> Self {
        divided(bytes, Self { exits: 0, ..PARTS })
    }

    /// The bytes of all of them.
    pub const fn total(&self) -> u64 {
        self.sessions + self.turns + self.learned + self.marks + self.exits
    }
}

/// `bytes` divided among the holdings in proportion to `parts`.
const fn divided(bytes: u64, parts: SiteHoldings) -> SiteHoldings {
    const fn part(bytes: u64, of: u64, total: u64) -> u64 {
        (bytes as u128 * of as u128 / total as u128) as u64
    }
    let total = parts.total();
    SiteHoldings {
        sessions: part(bytes, parts.sessions, total),
        turns: part(bytes, parts.turns, total),
        learned: part(bytes, parts.learned, total),
        marks: part(bytes, parts.marks, total),
        exits: part(bytes, parts.exits, total),
    }
}

impl fmt::Display for SiteHoldings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "sessions {}, turns {}, learned {}, marks {}, exits {}",
            Bytes(self.sessions),
            Bytes(self.turns),
            Bytes(self.learned),
            Bytes(self.marks),
            Bytes(self.exits),
        )
    }
}

#[cfg(test)]
#[path = "../../tests/unit/held/budget.rs"]
mod tests;
