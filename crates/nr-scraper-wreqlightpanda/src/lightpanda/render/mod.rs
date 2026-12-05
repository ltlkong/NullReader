//! Lightpanda as the light engine's renderer.

use std::fmt::Display;

use async_trait::async_trait;
use nr_scraper::interfaces::ScrapeError;
use nr_scraper::interfaces::tool::{RenderTool, ToolError};
use nr_shared::model::{Failure, FailureReason, Verb};

use crate::lightpanda::config::Config;

/// (`lightpanda_smoke`): every verb of a page, measured on Lightpanda 1.0.6.
const ACTS: [Verb; 9] = [
    Verb::Wait,
    Verb::WaitFor,
    Verb::Click,
    Verb::Type,
    Verb::Press,
    Verb::Scroll,
    Verb::Move,
    Verb::Select,
    Verb::Capture,
];

/// The connections Lightpanda serves at once: a page renders on a connection of its own.
const MOST_CONNECTIONS: usize = 16;

/// Lightpanda, the light engine's renderer, reached at its DevTools address.
#[derive(Debug)]
pub(crate) struct Lightpanda {
    cdp_url: String,
}

impl Lightpanda {
    /// Lightpanda at the address the `lightpanda` section names.
    pub(crate) fn new(cfg: Config) -> Self {
        Self {
            cdp_url: cfg.cdp_url,
        }
    }
}

#[async_trait]
impl RenderTool for Lightpanda {
    fn name(&self) -> &'static str {
        "lightpanda"
    }

    /// The address as configured.
    async fn endpoint(&self) -> Result<String, ToolError> {
        endpoint(&self.cdp_url)
    }

    fn most_tabs(&self) -> Option<usize> {
        Some(MOST_CONNECTIONS)
    }

    fn acts(&self) -> &'static [Verb] {
        &ACTS
    }

    /// Lightpanda's boxes are its own approximation from the elements' own styles (it loads no
    /// style sheet).
    fn lays_out(&self) -> bool {
        false
    }

    /// One connection to Lightpanda is one browser, with one browser context at a time.
    fn many_contexts(&self) -> bool {
        false
    }

    /// Something Lightpanda cannot do for us: "use a heavier engine".
    fn refused(&self, what: &str, err: &dyn Display) -> ScrapeError {
        Failure::new(
            FailureReason::RenderFailed,
            format!("lightpanda {what}: {err}"),
        )
        .into()
    }
}

/// `cdp_url` if it is a DevTools address (`ws://`, `wss://`).
fn endpoint(cdp_url: &str) -> Result<String, ToolError> {
    if cdp_url.starts_with("ws://") || cdp_url.starts_with("wss://") {
        return Ok(cdp_url.to_string());
    }
    Err(ToolError::new(format!(
        "lightpanda.cdp_url {cdp_url:?} must be a ws:// or wss:// URL"
    )))
}

#[cfg(test)]
#[path = "../../../tests/unit/lightpanda/render/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/live/lightpanda/render/mod.rs"]
mod live;
