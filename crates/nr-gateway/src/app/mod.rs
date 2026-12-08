//! Wiring: the services forwarded to, then serve.

use anyhow::Context as _;
use nr_shared::lifecycle::shutdown_token;
use nr_shared::machine::Machine;

use crate::config::Config;
use crate::routes;
use crate::services::{self, Upstream};

/// The services the routes forward to.
#[derive(Debug, Clone)]
pub(crate) struct AppState {
    /// Where a task is made and the capabilities are read.
    pub planner: Upstream,
    /// Where a task is read, with its files, and the seed sets and the proxy seeds are kept.
    pub worker: Upstream,
}

/// Run the gateway configured by `cfg`, sized from `machine`, until it is told to stop.
///
/// # Errors
/// When the HTTP client cannot be built, the listener cannot be bound or serving fails.
pub async fn run(cfg: Config, machine: Machine) -> anyhow::Result<()> {
    let shutdown = shutdown_token();
    let http = services::client().context("cannot build the gateway's HTTP client")?;
    let state = AppState {
        planner: Upstream::new(
            "planner",
            &cfg.infra.planner_url,
            http.clone(),
            cfg.forward_timeout,
        ),
        worker: Upstream::new("worker", &cfg.infra.worker_url, http, cfg.forward_timeout),
    };
    tracing::info!(
        %machine,
        planner = %cfg.infra.planner_url,
        worker = %cfg.infra.worker_url,
        forward_timeout_ms = cfg.forward_timeout.as_millis() as u64,
        in_flight = cfg.in_flight,
        uploads_in_flight = cfg.uploads_in_flight,
        "gateway ready"
    );
    let listener = nr_shared::http::bind(cfg.addr).await?;
    let app = routes::router(
        state,
        cfg.in_flight,
        cfg.uploads_in_flight,
        cfg.mcp_allowed_hosts,
        shutdown.clone(),
    );
    nr_shared::http::serve(app, listener, shutdown).await?;
    Ok(())
}
