//! Scraper runtime configuration: the `scraper` section of the config file.

pub(crate) mod machine;

use nr_shared::config::{ConfigFile, InfraConfig, Section, instance_id};
use nr_shared::machine::{Machine, Sampler};
use nr_shared::model::ScraperKind;
use serde::Deserialize;

use self::machine::Sizes;

/// Settings of the shared scraper runtime.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    /// Where Valkey, Postgres and the worker are, and how log lines are written.
    pub infra: InfraConfig,
    /// The kind this scraper registers as (the assembly's), and so the step pool it picks from.
    pub scraper: ScraperKind,
    /// This process's own name (`scraper-<kind>-<uuid>`), new on every start.
    pub instance: String,
    /// The share of the memory it has that its holdings are given (`machine`).
    pub memory_share: f64,
    /// The machine it runs on, as read at start.
    pub machine: Machine,
    /// The process's sampler, of which every capacity is made: the renderer makes its tabs' of it.
    pub sampler: Sampler,
    /// What is sized from the machine and the sampler (`machine`).
    pub sizes: Sizes,
}

/// The `scraper` section as written in the file.
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ScraperSection {
    memory_share: f64,
}

impl Default for ScraperSection {
    fn default() -> Self {
        Self {
            memory_share: machine::SHARE,
        }
    }
}

impl Section for ScraperSection {
    const NAME: &'static str = "scraper";
}

impl RuntimeConfig {
    /// `kind` is the assembly's; what is sized is sized from `machine`, and what is done at once is
    /// a capacity of `sampler`, the process's.
    ///
    /// # Errors
    /// `ConfigError` when the file is not YAML, its `scraper` section does not read (a key it does
    /// not know), or its `memory_share` is not more than 0 and at most 1.
    pub fn load(
        file: &ConfigFile,
        infra: InfraConfig,
        kind: ScraperKind,
        machine: &Machine,
        sampler: &Sampler,
    ) -> anyhow::Result<Self> {
        let s: ScraperSection = file.section()?;
        if !(s.memory_share > 0.0 && s.memory_share <= 1.0) {
            return Err(file
                .invalid(format!(
                    "scraper.memory_share must be more than 0 and at most 1 (got {})",
                    s.memory_share
                ))
                .into());
        }
        Ok(Self {
            infra,
            instance: instance_id(&format!("scraper-{kind}")),
            scraper: kind,
            memory_share: s.memory_share,
            machine: *machine,
            sampler: sampler.clone(),
            sizes: Sizes::of(machine, s.memory_share, sampler),
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/runtime/config/mod.rs"]
mod tests;
