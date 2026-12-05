//! The machine this process runs on, read once at start: its memory and usable cores.

use std::fmt;

pub use load_pace::{Capacity, Place, Reading, Sampler};

/// The memory this process has and the cores it may run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Machine {
    machine: load_pace::Machine,
}

/// The machine could not be read ([`Machine::read`]): what of it, and why, is its source.
#[derive(Debug, thiserror::Error)]
#[error("the machine cannot be read")]
pub struct MachineError(#[source] load_pace::ReadError);

/// Where the figure came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The container's limit (cgroup).
    Cgroup,
    /// The host's physical memory: no limit is set.
    Host,
    /// Given, not read (tests).
    Given,
}

impl Machine {
    /// Read the machine.
    ///
    /// # Errors
    /// [`MachineError`] when the system does not give the memory or the cores, or reports no
    /// memory.
    pub fn read() -> Result<Self, MachineError> {
        Ok(Self {
            machine: load_pace::Machine::read().map_err(MachineError)?,
        })
    }

    /// A machine of `memory` bytes and `cores` cores (at least one), given rather than read.
    pub fn of(memory: u64, cores: usize) -> Self {
        Self {
            machine: load_pace::Machine::of(memory, cores),
        }
    }

    /// The memory this process has, in bytes.
    pub fn memory(&self) -> u64 {
        self.machine.memory()
    }

    /// The cores this process may run on (at least one).
    pub fn cores(&self) -> usize {
        self.machine.cores()
    }

    /// Where the memory figure came from.
    pub fn source(&self) -> Source {
        if self.machine.given() {
            Source::Given
        } else if self.machine.limited() {
            Source::Cgroup
        } else {
            Source::Host
        }
    }

    /// `share` (0 to 1) of the memory, in bytes.
    pub fn share(&self, share: f64) -> u64 {
        (self.memory() as f64 * share.clamp(0.0, 1.0)) as u64
    }

    /// The process's sampler, started on this machine.
    ///
    /// # Errors
    /// [`MachineError`] when the memory of a machine read cannot be read.
    pub fn sampler(&self) -> Result<Sampler, MachineError> {
        Sampler::on(self.machine).map_err(MachineError)
    }
}

impl fmt::Display for Machine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let from = match self.source() {
            Source::Cgroup => "the container's limit",
            Source::Host => "the host's memory",
            Source::Given => "given",
        };
        write!(
            f,
            "{} ({from}), {} cores",
            Bytes(self.memory()),
            self.cores()
        )
    }
}

/// A number of bytes as a person reads it (`1.5 GiB`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bytes(pub u64);

impl fmt::Display for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
        let mut value = self.0 as f64;
        let mut unit = 0;
        while value >= 1024.0 && unit < UNITS.len() - 1 {
            value /= 1024.0;
            unit += 1;
        }
        if unit == 0 {
            write!(f, "{} B", self.0)
        } else {
            write!(f, "{value:.1} {}", UNITS[unit])
        }
    }
}

#[cfg(test)]
#[path = "../../tests/support/machine/places.rs"]
pub(crate) mod places;
#[cfg(test)]
#[path = "../../tests/unit/machine/mod.rs"]
mod tests;
