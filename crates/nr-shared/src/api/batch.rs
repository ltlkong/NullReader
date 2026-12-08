//! The body of `POST /v1/batch/scrape`, the bounds of its fields, and the check of what needs
//! nothing but the request ([`BatchScrapeRequest::check`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{Action, Format, Selector};

/// The most addresses a batch scrape may list (`urls`).
pub const BATCH_URLS_MOST: usize = 1_000;

/// Public request body of `POST /v1/batch/scrape`: a scrape's fields, with the addresses it lists in
/// place of its one `url`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(
    feature = "openapi",
    schema(example = json!({"urls": ["https://example.com/", "https://example.org/"]}))
)]
#[serde(deny_unknown_fields)]
pub struct BatchScrapeRequest {
    /// The pages to scrape, 1 to 1,000 absolute http or https URLs, each a scrape task of its own.
    pub urls: Vec<String>,
    /// What to produce for each page, as a scrape's `formats`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<String>))]
    pub formats: Vec<Format>,
    /// Wait for the batch and answer with every page's result.
    #[serde(default = "default_true")]
    #[cfg_attr(feature = "openapi", schema(default = true))]
    pub sync: bool,
    /// The country every page runs in, as a scrape's `country`. Not given: each page's is chosen by
    /// its own URL, as a scrape's is.
    #[cfg_attr(feature = "openapi", schema(example = "DE"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// Actions to run on each page once it is ready, in order, as a scrape's `actions`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    /// Values to read off each page by name, as a scrape's `selectors`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub selectors: BTreeMap<String, Selector>,
    /// The batch's time, in milliseconds from when it is made, from 1 to 3,600,000: its deadline,
    /// at which it ends with what it got. Not given: the deployment's time for a batch. Each page is
    /// given a scrape's time.
    #[cfg_attr(feature = "openapi", schema(example = 600_000))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

fn default_true() -> bool {
    true
}

#[cfg(feature = "server")]
impl BatchScrapeRequest {
    /// Its count of addresses and its time within their bounds (each address is checked by the
    /// planner, which cleans it).
    ///
    /// # Errors
    /// [`super::Refused`], the first field out of its bounds.
    pub fn check(&self) -> Result<(), super::Refused> {
        let got = self.urls.len();
        if !(1..=BATCH_URLS_MOST).contains(&got) {
            return Err(super::Refused::Urls { got });
        }
        super::refused::timeout(self.timeout_ms)
    }
}
