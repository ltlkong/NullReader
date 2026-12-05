//! What the worker sizes from the machine it runs on ([`nr_shared::machine`], read once at start),
//! in this one place.

use nr_shared::machine::Machine;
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
