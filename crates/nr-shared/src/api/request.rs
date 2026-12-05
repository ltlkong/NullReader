//! The body of `POST /v1/scrape`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{Action, Format, Selector};

/// Public request body of `POST /v1/scrape`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(
    feature = "openapi",
    schema(example = json!({"url": "https://example.com/", "formats": ["markdown"]}))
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
}

fn default_true() -> bool {
    true
}
