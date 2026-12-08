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

    /// The address as configured (its form checked as the config file loaded).
    async fn endpoint(&self) -> Result<String, ToolError> {
        Ok(self.cdp_url.clone())
    }

    fn most_tabs(&self) -> Option<usize> {
        Some(MOST_CONNECTIONS)
    }

    fn acts(&self) -> &'static [Verb] {
        &ACTS
    }

    /// Lightpanda styles a page by its sheets, linked ones too (it runs with `--load-resources
    /// stylesheet`), but says it lays nothing out: no element's place or size is read of it.
    fn lays_out(&self) -> bool {
        false
    }

    /// Lightpanda gives the elements of a shadow tree the document's style rules and none of their
    /// own tree's sheets (1.0.7 and the nightly of 2026-12-08). Drop this when it scopes a
    /// document's rules to its own tree.
    fn scopes_styles(&self) -> bool {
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

#[cfg(test)]
#[path = "../../../tests/live/lightpanda/render/mod.rs"]
mod live;
