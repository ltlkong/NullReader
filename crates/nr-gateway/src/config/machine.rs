//! What the gateway sizes from the machine it runs on ([`nr_shared::machine`], read once at start).

use nr_shared::api::BODY_LIMIT_BYTES;
use nr_shared::machine::Machine;

/// The requests on `/v1` it processes at once.
pub(crate) fn in_flight(machine: &Machine) -> usize {
    let quarter = usize::try_from(machine.memory() / 4).unwrap_or(usize::MAX);
    (quarter / BODY_LIMIT_BYTES).max(1)
}

#[cfg(test)]
#[path = "../../tests/unit/config/machine.rs"]
mod tests;
