//! The configuration file, `config.yaml`.

mod args;
mod file;
mod infra;

pub use file::{ConfigError, ConfigFile, DEFAULT_PATH, Section};
pub use infra::InfraConfig;

/// Unique identity of this process, used as consumer name and reply channel.
pub fn instance_id(service: &str) -> String {
    format!("{service}-{}", uuid::Uuid::now_v7().simple())
}

#[cfg(test)]
#[path = "../../tests/unit/config/mod.rs"]
mod tests;
