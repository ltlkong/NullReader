//! What the gateway sizes from the machine it runs on ([`nr_shared::machine`], read once at start).

use nr_shared::api::{BODY_LIMIT_BYTES, UPLOAD_LIMIT_BYTES};
use nr_shared::machine::Machine;

/// The requests on `/v1` (but `POST /v1/parse`) and `/mcp` it processes at once.
pub(crate) fn in_flight(machine: &Machine) -> usize {
    (quarter(machine) / BODY_LIMIT_BYTES).max(1)
}

/// The files uploaded to be parsed (`POST /v1/parse`) it forwards at once.
pub(crate) fn uploads_in_flight(machine: &Machine) -> usize {
    (quarter(machine) / UPLOAD_LIMIT_BYTES).max(1)
}

/// A quarter of the memory it has.
fn quarter(machine: &Machine) -> usize {
    usize::try_from(machine.memory() / 4).unwrap_or(usize::MAX)
}

#[cfg(test)]
#[path = "../../tests/unit/config/machine.rs"]
mod tests;
