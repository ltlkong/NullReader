//! What a scraper sizes from its machine ([`nr_shared::machine`], read once at start).

use std::fmt;

use nr_shared::machine::{Bytes, Capacity, Machine, Sampler, Share};

use crate::engine::heavy::HeavySizes;
use crate::engine::light::LightSizes;

/// The share of the memory a scraper gives its holdings by default.
pub(crate) const SHARE: Share = Share::constant(0.0625);

/// What a browser page takes.
pub(crate) const PAGE_BYTES: u64 = 256 << 20;

/// The bytes each of a scraper's holdings is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holdings {
    /// The loaded session bundles.
    pub bundles: u64,
    /// The visitors' connections the light engine keeps between steps (warm states' and sessions').
    pub connections: u64,
    /// The delivered pages waiting to be filed or being filed among their sites' templates.
    pub filings: u64,
    /// The resource store's resource bodies and agreed heads.
    pub resources: u64,
}

impl Holdings {
    /// `share` of what `machine` has, divided.
    pub fn of(machine: &Machine, share: f64) -> Self {
        let all = machine.share(share);
        let bundles = all / 4;
        let connections = all / 16;
        let filings = all / 16;
        Self {
            bundles,
            connections,
            filings,
            resources: all - bundles - connections - filings,
        }
    }
}

impl fmt::Display for Holdings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "session bundles {}, kept connections {}, filings {}, resources {}",
            Bytes(self.bundles),
            Bytes(self.connections),
            Bytes(self.filings),
            Bytes(self.resources)
        )
    }
}

/// What the delivered pages filed among their sites' templates take.
#[derive(Debug, Clone)]
pub struct Filings {
    /// How many are filed at once.
    pub at_once: Capacity,
    /// What the pages waiting to be filed or being filed may weigh in all ([`Holdings::filings`]).
    pub bytes: u64,
}

/// Everything a scraper sizes from the machine; the assembly gives the engine theirs.
#[derive(Debug, Clone)]
pub struct Sizes {
    pub held: Holdings,
    pub heavy: HeavySizes,
    pub light: LightSizes,
    /// The delivered pages filed among their sites' templates.
    pub filings: Filings,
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
            heavy: HeavySizes::of(room, sampler),
            light: LightSizes {
                steps: sampler.capacity(),
                connections: held.connections,
            },
            filings: Filings {
                at_once: sampler.capacity(),
                bytes: held.filings,
            },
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
            self.filings.at_once.current()
        )
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/runtime/config/machine.rs"]
mod tests;
