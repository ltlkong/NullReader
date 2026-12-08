//! How much the heavy engine keeps open, as the runtime sizes it from the machine and the process's
//! load ([`crate::runtime::config::machine`]), and how long a parked page stays parked.

use std::time::Duration;

use nr_shared::machine::{Capacity, Sampler};

/// The places of the browser's room kept for the page that measures the browser (`measure`): it
/// is opened beside a step's page, outside the steps' places (owner, 2026-12-06).
const MEASURING: usize = 1;

/// The heavy engine's pages and steps.
#[derive(Debug, Clone)]
pub struct HeavySizes {
    /// Pages open at once for steps, within the room the steps have ([`HeavySizes::for_steps`]).
    pub pages: Capacity,
    /// The pages open and parked together at most: what the browser's memory holds, the
    /// measurement's place among them.
    pub room: usize,
    /// Steps at once: those beyond the open pages wait for one.
    pub steps: Capacity,
}

impl HeavySizes {
    /// A browser's room of `room` pages, what is done at once a capacity of `sampler`, the steps'
    /// pages within the room the measurement leaves them.
    pub fn of(room: usize, sampler: &Sampler) -> Self {
        Self {
            pages: sampler.capacity_within(for_steps(room)),
            room,
            steps: sampler.capacity(),
        }
    }

    /// The pages the steps have, open and parked: the browser's room but the measurement's place,
    /// never none.
    pub(super) fn for_steps(&self) -> usize {
        for_steps(self.room)
    }
}

/// Of a browser's room of `room` pages, those the steps have ([`HeavySizes::for_steps`]).
fn for_steps(room: usize) -> usize {
    room.saturating_sub(MEASURING).max(1)
}

/// A parked page unused this long is closed.
pub(super) const WARM_IDLE: Duration = Duration::from_secs(120);

/// Steps one page serves before it is closed, bounding the state it gathers.
pub(super) const WARM_MOST_USES: u32 = 50;
