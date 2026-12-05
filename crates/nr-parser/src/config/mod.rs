//! Parser runtime configuration.

pub(crate) mod machine;

use nr_shared::config::{ConfigFile, InfraConfig};
use nr_shared::machine::{Capacity, Machine};

/// The parser's configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// The top-level keys every service shares: where Valkey and the worker are, and how logs are
    /// written.
    pub infra: InfraConfig,
    /// The parses it runs at once ([`machine::parses`]).
    pub(crate) parses: Capacity,
}

impl Config {
    /// The configuration in `file`, with what is sized from `machine`.
    ///
    /// # Errors
    /// When the memory of `machine` cannot be read.
    pub fn load(_file: &ConfigFile, infra: InfraConfig, machine: &Machine) -> anyhow::Result<Self> {
        Ok(Self {
            infra,
            parses: machine::parses(machine)?,
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/config/mod.rs"]
mod tests;
