//! Scraper runtime configuration: the `scraper` section of the config file, and the light
//! engine's (`light`).

mod light;
pub(crate) mod machine;

use nr_shared::config::{ConfigFile, InfraConfig, Section, instance_id};
use nr_shared::machine::{Machine, Sampler, Share};
use nr_shared::model::ScraperKind;
use serde::Deserialize;

pub use self::light::LightConfig;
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
    pub memory_share: Share,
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
    memory_share: Share,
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
    /// The runtime of the scraper of `kind` (the assembly's `KIND`), configured by `file`: its
    /// shared keys, its `scraper` section, and what is sized from the machine it runs on and from
    /// the process's sampler.
    ///
    /// # Errors
    /// When the file is not YAML, its shared keys or its `scraper` section do not read (a key it
    /// does not know, a `memory_share` not more than 0 and at most 1), or the machine cannot be
    /// read.
    ///
    /// # Panics
    /// When `kind` is not a valid kind name.
    pub fn load(file: &ConfigFile, kind: &'static str) -> anyhow::Result<Self> {
        let machine = Machine::read()?;
        let sampler = machine.sampler()?;
        Self::of(
            file,
            file.infra()?,
            ScraperKind::from_static(kind),
            &machine,
            &sampler,
        )
    }

    /// `kind`'s runtime on `machine`, what is done at once a capacity of `sampler`.
    fn of(
        file: &ConfigFile,
        infra: InfraConfig,
        kind: ScraperKind,
        machine: &Machine,
        sampler: &Sampler,
    ) -> anyhow::Result<Self> {
        let s: ScraperSection = file.section()?;
        Ok(Self {
            infra,
            instance: instance_id(&service(&kind)),
            scraper: kind,
            memory_share: s.memory_share,
            machine: *machine,
            sampler: sampler.clone(),
            sizes: Sizes::of(machine, s.memory_share.get(), sampler),
        })
    }

    /// The name its logs start under and its instances are named by: `scraper-<kind>`.
    pub(crate) fn service(&self) -> String {
        service(&self.scraper)
    }
}

fn service(kind: &ScraperKind) -> String {
    format!("scraper-{kind}")
}

#[cfg(test)]
#[path = "../../../tests/unit/runtime/config/mod.rs"]
mod tests;
