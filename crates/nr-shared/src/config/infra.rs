//! The top-level keys of the file: infrastructure every service shares.

use crate::telemetry::LogFormat;

/// Top-level keys, in file order.
pub(super) const KEYS: &[&str] = &[
    "valkey_url",
    "postgres_url",
    "planner_url",
    "worker_url",
    "log_format",
];

/// The top-level keys every service shares.
#[derive(Debug, Clone)]
pub struct InfraConfig {
    /// Where Valkey is reached (`redis://host:port`).
    pub valkey_url: String,
    /// No default: required by the services that use Postgres, ignored by the others.
    pub postgres_url: Option<String>,
    /// Where the gateway reaches the planner.
    pub planner_url: String,
    /// Where the other services reach the worker.
    pub worker_url: String,
    /// How log lines are written.
    pub log_format: LogFormat,
}

impl Default for InfraConfig {
    fn default() -> Self {
        Self {
            valkey_url: "redis://127.0.0.1:6379".into(),
            postgres_url: None,
            planner_url: "http://127.0.0.1:8090".into(),
            worker_url: "http://127.0.0.1:8092".into(),
            log_format: LogFormat::default(),
        }
    }
}
