//! How much the heavy engine keeps open, as the runtime sizes it from the machine and the process's
//! load ([`crate::runtime::config::machine`]), and how long a parked page stays parked.

use std::time::Duration;

use nr_shared::machine::Capacity;

/// The heavy engine's pages and steps.
#[derive(Debug, Clone)]
pub struct HeavySizes {
    /// Pages open at once, within `room`.
    pub pages: Capacity,
    /// The pages open and parked together at most: what the browser's memory holds.
    pub room: usize,
    /// Steps at once: those beyond the open pages wait for one.
    pub steps: Capacity,
}

/// A parked page unused this long is closed.
pub(super) const WARM_IDLE: Duration = Duration::from_secs(120);

/// Steps one page serves before it is closed, bounding the state it gathers.
pub(super) const WARM_MOST_USES: u32 = 50;
