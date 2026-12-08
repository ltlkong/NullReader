//! The configuration file, `config.yaml`.

mod args;
mod file;
mod infra;
mod results;

pub use file::{ConfigError, ConfigFile, DEFAULT_PATH, Section};
pub use infra::InfraConfig;
pub use results::ResultsSection;

/// Unique identity of this process, used as consumer name and reply channel.
///
/// Made from the wall clock, not the process's [`Clock`](crate::time::Clock): it is made as the
/// configuration loads, before the stores that hand the clock down exist, and only its uniqueness
/// is read.
#[expect(
    clippy::disallowed_methods,
    reason = "made before the stores that hand the clock down exist; only its uniqueness is read"
)]
pub fn instance_id(service: &str) -> String {
    format!("{service}-{}", uuid::Uuid::now_v7().simple())
}

#[cfg(test)]
#[path = "../../tests/unit/config/mod.rs"]
mod tests;
