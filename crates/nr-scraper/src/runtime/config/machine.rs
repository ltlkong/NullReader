//! What a scraper sizes from its machine ([`nr_shared::machine`], read once at start).

use std::fmt;

use nr_shared::machine::{Bytes, Capacity, Machine, Sampler};

use crate::engine::heavy::HeavySizes;
use crate::engine::light::LightSizes;

/// The share of the memory a scraper gives its holdings by default.
pub(crate) const SHARE: f64 = 0.0625;

/// What a browser page takes.
pub(crate) const PAGE_BYTES: u64 = 256 << 20;

/// The bytes each of a scraper's holdings is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holdings {
    /// The loaded session bundles.
    pub bundles: u64,
    /// The light engine's warm origins.
    pub warm_origins: u64,
    /// The resource store's resource bodies and agreed heads.
    pub resources: u64,
}

impl Holdings {
    /// `share` of what `machine` has, divided.
    pub fn of(machine: &Machine, share: f64) -> Self {
        let all = machine.share(share);
        let bundles = all / 4;
        let warm_origins = all / 256;
        Self {
            bundles,
            warm_origins,
            resources: all - bundles - warm_origins,
        }
    }
}

impl fmt::Display for Holdings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "session bundles {}, warm origins {}, resources {}",
            Bytes(self.bundles),
            Bytes(self.warm_origins),
            Bytes(self.resources)
        )
    }
}

/// Everything a scraper sizes from the machine; the assembly gives the engine theirs.
#[derive(Debug, Clone)]
pub struct Sizes {
    pub held: Holdings,
    pub heavy: HeavySizes,
    pub light: LightSizes,
    /// The delivered pages filed at once.
    pub filings: Capacity,
}

impl Sizes {
    /// What `machine` allows, `share` of its memory given to the holdings, what is done at once a
    /// capacity of `sampler`.
    pub fn of(machine: &Machine, share: f64, sampler: &Sampler) -> Self {
        let held = Holdings::of(machine, share);
        let room = usize::try_from(machine.memory() / 2 / PAGE_BYTES)
            .unwrap_or(usize::MAX)
            .max(1);
        Self {
            held,
            heavy: HeavySizes {
                pages: sampler.capacity_within(room),
                room,
                steps: sampler.capacity(),
            },
            light: LightSizes {
                steps: sampler.capacity(),
                warm_origins: held.warm_origins,
            },
            filings: sampler.capacity(),
        }
    }
}

impl fmt::Display for Sizes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let HeavySizes { pages, room, steps } = &self.heavy;
        write!(
            f,
            "{}; heavy: {} pages within a room of {room}, {} steps; light: {} steps; {} filings, each at the start",
            self.held,
            pages.current(),
            steps.current(),
            self.light.steps.current(),
            self.filings.current()
        )
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/runtime/config/machine.rs"]
mod tests;
