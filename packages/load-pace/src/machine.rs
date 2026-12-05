//! The machine a process runs on.

use std::error::Error;

use sysinfo::{MemoryRefreshKind, System};

/// What of the machine could not be read, with why as its source when the system said.
#[derive(Debug, thiserror::Error)]
#[error("{what}")]
pub struct ReadError {
    what: &'static str,
    #[source]
    source: Option<Box<dyn Error + Send + Sync>>,
}

impl ReadError {
    fn because(what: &'static str, source: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self {
            what,
            source: Some(source.into()),
        }
    }
}

/// The memory a process has and the cores it may run on, as read or as given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Machine {
    memory: u64,
    limited: bool,
    cores: usize,
    given: bool,
}

impl Machine {
    /// Read the machine.
    ///
    /// # Errors
    /// [`ReadError`] when the system does not give the memory or the cores, or reports no memory.
    pub fn read() -> Result<Self, ReadError> {
        let mut memory = Memory::open()?;
        let (total, limited) = memory.total();
        if total == 0 {
            return Err(ReadError {
                what: "the machine reports no memory",
                source: None,
            });
        }
        Ok(Self {
            memory: total,
            limited,
            cores: cores()?,
            given: false,
        })
    }

    /// A machine of `memory` bytes and `cores` cores (at least one), given rather than read.
    pub fn of(memory: u64, cores: usize) -> Self {
        Self {
            memory,
            limited: false,
            cores: cores.max(1),
            given: true,
        }
    }

    /// The memory the process has, in bytes.
    pub fn memory(&self) -> u64 {
        self.memory
    }

    /// The memory is its container's limit, not the host's.
    pub fn limited(&self) -> bool {
        self.limited
    }

    /// The cores the process may run on (at least one).
    pub fn cores(&self) -> usize {
        self.cores
    }

    /// The machine was given ([`Machine::of`]), not read.
    pub fn given(&self) -> bool {
        self.given
    }
}

/// The cores the process may run on.
fn cores() -> Result<usize, ReadError> {
    Ok(std::thread::available_parallelism()
        .map_err(|e| ReadError::because("the machine's cores cannot be read", e))?
        .get())
}

/// The memory of the process's machine or container, read again on each ask.
pub(crate) struct Memory {
    system: System,
}

/// What the memory reads as at one moment, in bytes.
struct Reading {
    total: u64,
    free: u64,
    limited: bool,
}

impl Memory {
    pub(crate) fn open() -> Result<Self, ReadError> {
        Ok(Self {
            system: System::new()
                .map_err(|e| ReadError::because("the machine's memory cannot be read", e))?,
        })
    }

    fn read(&mut self) -> Reading {
        self.system
            .refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        let host = self.system.total_memory();
        match self.system.cgroup_limits() {
            Some(limits) if limits.total_memory > 0 && limits.total_memory < host => Reading {
                total: limits.total_memory,
                free: limits.free_memory,
                limited: true,
            },
            _ => Reading {
                total: host,
                free: self.system.available_memory(),
                limited: false,
            },
        }
    }

    /// The memory the process has, and whether it is its container's limit.
    fn total(&mut self) -> (u64, bool) {
        let read = self.read();
        (read.total, read.limited)
    }

    /// The share of its memory free to the process now (0 to 1); none when the system reports no
    /// memory.
    pub(crate) fn free_share(&mut self) -> Option<f64> {
        let read = self.read();
        (read.total > 0).then(|| (read.free as f64 / read.total as f64).clamp(0.0, 1.0))
    }
}
