//! Gateway configuration: the `gateway` section of the config file.

pub(crate) mod machine;

use std::net::SocketAddr;
use std::time::Duration;

use nr_shared::api::LONGEST_WAIT_MS;
use nr_shared::config::{ConfigFile, InfraConfig, Section};
use nr_shared::machine::Machine;
use serde::Deserialize;

/// The gateway's configuration, loaded from the config file.
#[derive(Debug, Clone)]
pub struct Config {
    /// The top-level keys every service shares.
    pub infra: InfraConfig,
    /// The address the public API listens on (`gateway.addr`).
    pub addr: SocketAddr,
    /// The longest a forwarded request's answer is waited for.
    pub forward_timeout: Duration,
    /// API and MCP requests processed at once, but the files uploaded to be parsed.
    pub in_flight: usize,
    /// Files uploaded to be parsed (`POST /v1/parse`) forwarded at once.
    pub uploads_in_flight: usize,
    /// Extra hostnames or authorities accepted by the MCP transport.
    pub mcp_allowed_hosts: Vec<String>,
}

/// The `gateway` section as written in the file.
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct GatewaySection {
    addr: SocketAddr,
    forward_timeout_ms: u64,
    mcp_allowed_hosts: Vec<String>,
}

impl Default for GatewaySection {
    fn default() -> Self {
        Self {
            addr: SocketAddr::from(([0, 0, 0, 0], 8088)),
            // The longest deadline, an hour, the 2 s the planner holds a sync request past its
            // deadline, and 3 s for the planner's answer to come back.
            forward_timeout_ms: LONGEST_WAIT_MS + 3_000,
            mcp_allowed_hosts: Vec::new(),
        }
    }
}

impl Section for GatewaySection {
    const NAME: &'static str = "gateway";
}

impl Config {
    /// The configuration in `file`, with what is sized from `machine`.
    ///
    /// # Errors
    /// `ConfigError`, naming the file, when the `gateway` section does not read or
    /// `gateway.forward_timeout_ms` is not longer than the longest the planner holds a sync request
    /// ([`LONGEST_WAIT_MS`]).
    pub fn load(file: &ConfigFile, infra: InfraConfig, machine: &Machine) -> anyhow::Result<Self> {
        let s: GatewaySection = file.section()?;
        if s.forward_timeout_ms <= LONGEST_WAIT_MS {
            return Err(file
                .invalid(format!(
                    "gateway.forward_timeout_ms must be more than {LONGEST_WAIT_MS}, the \
                     longest the planner holds a sync request (got {})",
                    s.forward_timeout_ms
                ))
                .into());
        }
        Ok(Self {
            infra,
            addr: s.addr,
            forward_timeout: Duration::from_millis(s.forward_timeout_ms),
            in_flight: machine::in_flight(machine),
            uploads_in_flight: machine::uploads_in_flight(machine),
            mcp_allowed_hosts: s.mcp_allowed_hosts,
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/config/mod.rs"]
mod tests;
