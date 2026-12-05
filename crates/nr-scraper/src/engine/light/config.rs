use nr_shared::config::{ConfigFile, Section};
use nr_shared::machine::Capacity;
use serde::Deserialize;

use crate::net::relay::RelayConfig;

/// Settings of the standard light engine, whatever its adaptors.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LightConfig {
    /// Required with a renderer: where the renderer reaches the relay and the CA it terminates TLS
    /// with.
    pub relay: Option<RelayConfig>,
}

/// What the light engine does at once and holds.
#[derive(Debug, Clone)]
pub struct LightSizes {
    /// Steps at once.
    pub steps: Capacity,
    /// What its warm origins (`crate::warm::RecentOrigins`) may weigh, in bytes.
    pub warm_origins: u64,
}

impl Section for LightConfig {
    const NAME: &'static str = "light";
}

impl LightConfig {
    /// The `light` section of `file`, all defaults when it is absent.
    ///
    /// # Errors
    /// `ConfigError` when the file is not YAML or the section does not read.
    pub fn load(file: &ConfigFile) -> anyhow::Result<Self> {
        Ok(file.section()?)
    }
}
