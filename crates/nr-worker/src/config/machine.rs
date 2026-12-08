//! What the worker sizes from the machine it runs on ([`nr_shared::machine`], read once at start),
//! in this one place.

use nr_shared::machine::{Capacity, Machine, ReadError};
use nr_shared::records;

/// The share of the memory the seed kinds' listings may weigh.
const SEED_LISTINGS: f64 = 1.0 / 1024.0;

/// Its Postgres pool's connections ([`records::connections`]).
pub(crate) fn pg_connections(machine: &Machine) -> u32 {
    records::connections(machine)
}

/// The bytes the seed kinds' listings may weigh in all.
pub(crate) fn seed_listings(machine: &Machine) -> u64 {
    machine.share(SEED_LISTINGS)
}

/// What the worker does at once, each a capacity of its one sampler, moved by its load.
#[derive(Debug, Clone)]
pub(crate) struct AtOnce {
    /// The proxy seeds' health checks.
    pub checks: Capacity,
    /// The objects moved to the remote store.
    pub moves: Capacity,
}

/// What it does at once ([`AtOnce`]), its sampler started on `machine`.
///
/// # Errors
/// [`ReadError`] when the memory of the machine cannot be read.
pub(crate) fn at_once(machine: &Machine) -> Result<AtOnce, ReadError> {
    let sampler = machine.sampler()?;
    Ok(AtOnce {
        checks: sampler.capacity(),
        moves: sampler.capacity(),
    })
}
