//! What the planner sizes from the machine ([`nr_shared::machine`]).

use std::fmt;

use nr_shared::held::budget::SiteHoldings;
use nr_shared::machine::{Bytes, Capacity, Machine, ReadError, Share};
use nr_shared::records;

/// The share of the memory the planner gives its holdings by default.
pub(crate) const SHARE: Share = Share::constant(0.125);

/// Of the planner's holdings, the origins' templates' part.
const TEMPLATES: f64 = 0.1;

/// The bytes each of the planner's holdings is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Holdings {
    /// Every holding's bytes together.
    pub total: u64,
    /// The origins' templates.
    pub templates: u64,
    /// What is read of a site.
    pub site: SiteHoldings,
}

impl Holdings {
    /// `share` of what `machine` has, divided.
    pub(crate) fn of(machine: &Machine, share: f64) -> Self {
        let total = machine.share(share);
        let templates = (total as f64 * TEMPLATES) as u64;
        Self {
            total,
            templates,
            site: SiteHoldings::planning(total - templates),
        }
    }
}

impl fmt::Display for Holdings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} in all: templates {}, {}",
            Bytes(self.total),
            Bytes(self.templates),
            self.site
        )
    }
}

/// Its Postgres pool's connections ([`records::connections`]).
pub(crate) fn pg_connections(machine: &Machine) -> u32 {
    records::connections(machine)
}

/// How many tasks it plans or ends at once.
///
/// # Errors
/// [`ReadError`] when the memory of the machine cannot be read.
pub(crate) fn tasks(machine: &Machine) -> Result<Capacity, ReadError> {
    Ok(machine.sampler()?.capacity())
}

#[cfg(test)]
#[path = "../../tests/unit/config/machine.rs"]
mod tests;
