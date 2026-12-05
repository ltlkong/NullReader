//! What the parser sizes from the machine it runs on ([`nr_shared::machine`], read once at start),
//! in this one place.

use nr_shared::machine::{Capacity, Machine, MachineError};

/// How many parses it runs at once.
///
/// # Errors
/// [`MachineError`] when the memory of the machine cannot be read.
pub(crate) fn parses(machine: &Machine) -> Result<Capacity, MachineError> {
    Ok(machine.sampler()?.capacity())
}
