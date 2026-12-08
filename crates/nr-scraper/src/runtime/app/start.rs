//! A scraper's one start. Its assembly loads the whole of its config ([`RuntimeConfig::load`] and
//! its own sections), then calls [`Scraper::start`], builds its engine and [`Scraper::serve`]s it.

use nr_shared::config::{ConfigError, ConfigFile};
use nr_shared::lifecycle;
use tokio_util::sync::CancellationToken;

use crate::engine::ScrapeEngine;
use crate::runtime::config::RuntimeConfig;

/// A scraper whose config is loaded: `--check-config` has exited, logging is on under
/// `scraper-<kind>`, and it is told to stop at SIGINT or SIGTERM.
#[derive(Debug)]
pub struct Scraper {
    runtime: RuntimeConfig,
    shutdown: CancellationToken,
}

impl Scraper {
    /// Once the assembly has loaded all it reads of `file`: with `--check-config`, print what was
    /// read and exit here; else start logging. The engine is built after, so its building is
    /// logged.
    ///
    /// # Errors
    /// [`ConfigError`] with `--check-config` when the file's top-level keys cannot be read.
    pub fn start(file: &ConfigFile, runtime: RuntimeConfig) -> Result<Self, ConfigError> {
        lifecycle::started(file, &runtime.service(), runtime.infra.log_format)?;
        Ok(Self {
            runtime,
            shutdown: lifecycle::shutdown_token(),
        })
    }

    /// What it runs with, its engine's sizes among them.
    pub fn runtime(&self) -> &RuntimeConfig {
        &self.runtime
    }

    /// Cancelled when it is told to stop; its assembly may cancel it too, to stop serving.
    pub fn shutdown(&self) -> &CancellationToken {
        &self.shutdown
    }

    /// Serve steps with `engine` until it is told to stop.
    ///
    /// # Errors
    /// When it cannot start: Valkey cannot be reached, or the stored seed data is missing or does
    /// not check.
    pub async fn serve(self, engine: impl ScrapeEngine) -> anyhow::Result<()> {
        super::run(self.runtime, engine, self.shutdown).await
    }
}
