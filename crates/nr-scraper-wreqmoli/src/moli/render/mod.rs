//! moli as the light engine's renderer.

use std::fmt::Display;

use async_trait::async_trait;
use nr_scraper::interfaces::ScrapeError;
use nr_scraper::interfaces::tool::{RenderTool, ToolError};
use nr_shared::model::{Failure, FailureReason, Verb};

use crate::moli::config::Config;

/// (`moli_smoke`): `wait`, `wait_for` and `select` and `press` (key events).
const ACTS: [Verb; 5] = [
    Verb::Wait,
    Verb::WaitFor,
    Verb::Press,
    Verb::Select,
    Verb::Capture,
];

/// moli, the light engine's renderer, reached at its DevTools address.
#[derive(Debug)]
pub(crate) struct Moli {
    cdp_url: String,
}

impl Moli {
    /// moli at the address the `moli` section names.
    pub(crate) fn new(cfg: Config) -> Self {
        Self {
            cdp_url: cfg.cdp_url,
        }
    }
}

#[async_trait]
impl RenderTool for Moli {
    fn name(&self) -> &'static str {
        "moli"
    }

    /// The address as configured (its form checked as the config file loaded); an `http(s)://`
    /// one is discovered as it is connected to.
    async fn endpoint(&self) -> Result<String, ToolError> {
        Ok(self.cdp_url.clone())
    }

    fn acts(&self) -> &'static [Verb] {
        &ACTS
    }

    /// moli builds the document and runs its scripts, but lays nothing out.
    fn lays_out(&self) -> bool {
        false
    }

    /// Something moli cannot do for us: "use a heavier engine".
    fn refused(&self, what: &str, err: &dyn Display) -> ScrapeError {
        Failure::new(FailureReason::RenderFailed, format!("moli {what}: {err}")).into()
    }
}

#[cfg(test)]
#[path = "../../../tests/live/moli/render/mod.rs"]
mod live;
