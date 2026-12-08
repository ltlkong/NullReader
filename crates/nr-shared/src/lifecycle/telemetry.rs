//! Logging: how log lines are written ([`LogFormat`]) and the subscriber every service installs as
//! it starts ([`init`], through [`super::started`]).

use serde::Deserialize;
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

/// How log lines are written (`log_format` in the config file).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    /// Compact human-readable lines.
    #[default]
    Text,
    /// Structured output for production log shipping.
    Json,
}

/// Install the global tracing subscriber.
///
/// # Panics
/// When `RUST_LOG` is set but does not read as a filter (the panic says why), or when a global
/// subscriber is already installed (called twice).
pub fn init(service: &str, format: LogFormat) {
    let filter =
        filter(std::env::var(EnvFilter::DEFAULT_ENV)).unwrap_or_else(|why| panic!("{why}"));
    let registry = tracing_subscriber::registry().with(filter);
    match format {
        LogFormat::Json => registry.with(fmt::layer().json()).init(),
        LogFormat::Text => registry.with(fmt::layer().compact()).init(),
    }
    tracing::info!(service, "starting");
}

/// The filter `RUST_LOG` (as read) names: `info` when unset.
fn filter(read: Result<String, std::env::VarError>) -> Result<EnvFilter, String> {
    match read {
        Err(std::env::VarError::NotPresent) => Ok(EnvFilter::new("info")),
        Err(err) => Err(format!(
            "RUST_LOG does not read: {err}; the service does not start"
        )),
        Ok(directives) => EnvFilter::try_new(&directives).map_err(|err| {
            format!("RUST_LOG {directives:?} does not read: {err}; the service does not start")
        }),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/lifecycle/telemetry.rs"]
mod tests;
