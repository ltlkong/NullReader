//! The body of `POST /v1/scrape`, and the check of what needs nothing but the request
//! ([`ScrapeRequest::check`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{Action, Format, Selector};

/// Public request body of `POST /v1/scrape`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(
    feature = "openapi",
    schema(example = json!({"url": "https://example.com/"}))
)]
#[serde(deny_unknown_fields)]
pub struct ScrapeRequest {
    /// The page to scrape: an absolute http or https URL.
    #[cfg_attr(feature = "openapi", schema(example = "https://example.com/"))]
    pub url: String,
    /// What to produce for the page: formats that the running scrapers and parsers serve.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<String>))]
    pub formats: Vec<Format>,
    /// Wait for the task and answer with its storage keys.
    #[serde(default = "default_true")]
    #[cfg_attr(feature = "openapi", schema(default = true))]
    pub sync: bool,
    /// The country the task runs in, its preferred exit market, as an ISO 3166-1 alpha-2 code.
    #[cfg_attr(feature = "openapi", schema(example = "DE"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// Actions to run on the page once it is ready, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    /// Values to read off the page by name, by the parser that reads them when the format it
    /// outputs is asked for.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub selectors: BTreeMap<String, Selector>,
    /// The task's time, in milliseconds from when it is made, from 1 to 3,600,000: its deadline.
    /// Not given: the deployment's time for a scrape.
    #[cfg_attr(feature = "openapi", schema(example = 10_000))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// The oldest stored page it takes instead of fetching the page again, in milliseconds from
    /// when that page was fetched: from 0 to the deployment's `results.keep_days` in milliseconds.
    /// 0 takes none: the page is fetched. Not given: the deployment's default
    /// (`planner.default_max_age_ms`). A request whose actions must really run on the site names 0.
    #[cfg_attr(feature = "openapi", schema(example = 3_600_000))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_age_ms: Option<u64>,
}

fn default_true() -> bool {
    true
}

impl ScrapeRequest {
    /// A sync scrape of `url` asking `formats`, with nothing else named: the body a client starts
    /// from, as the API reads one that names nothing more.
    pub fn new(url: impl Into<String>, formats: Vec<Format>) -> Self {
        Self {
            url: url.into(),
            formats,
            sync: true,
            country: None,
            actions: Vec::new(),
            selectors: BTreeMap::new(),
            timeout_ms: None,
            max_age_ms: None,
        }
    }
}

#[cfg(feature = "server")]
impl ScrapeRequest {
    /// Its time within its bounds.
    ///
    /// # Errors
    /// [`super::Refused`]: `timeout_ms` out of its bounds.
    pub fn check(&self) -> Result<(), super::Refused> {
        super::refused::timeout(self.timeout_ms)
    }
}
