//! The body of `POST /v1/search`, the bounds of its fields, and the check of what needs nothing but
//! the request ([`SearchRequest::check`]).

use serde::{Deserialize, Serialize};

/// The most results a search may list (`limit`).
pub const SEARCH_LIMIT_MOST: u32 = 50;
/// A search's `limit` when it gives none.
pub const SEARCH_LIMIT_DEFAULT: u32 = 10;
/// The most characters a search's `query` may have once trimmed (and at least one).
pub const QUERY_MOST_CHARS: usize = 500;

/// Public request body of `POST /v1/search`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(example = json!({"query": "rust programming language"})))]
#[serde(deny_unknown_fields)]
pub struct SearchRequest {
    /// What is searched for: 1 to 500 characters once trimmed.
    #[cfg_attr(feature = "openapi", schema(example = "rust programming language"))]
    pub query: String,
    /// The search engine whose result pages are read, or the name of a third-party search API the
    /// deployment registered.
    #[cfg_attr(feature = "openapi", schema(example = "bing"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// Wait for the search and answer with its list.
    #[serde(default = "default_true")]
    #[cfg_attr(feature = "openapi", schema(default = true))]
    pub sync: bool,
    /// The country the search and every page of it runs in, as a scrape's `country`.
    #[cfg_attr(feature = "openapi", schema(example = "DE"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// The results listed at most, from 1 to 50. Defaults to 10.
    #[serde(default = "default_limit")]
    #[cfg_attr(feature = "openapi", schema(default = 10))]
    pub limit: u32,
}

fn default_true() -> bool {
    true
}

fn default_limit() -> u32 {
    SEARCH_LIMIT_DEFAULT
}

#[cfg(feature = "server")]
impl SearchRequest {
    /// Its limit and query within their bounds.
    ///
    /// # Errors
    /// [`super::Refused`], the first field out of its bounds.
    pub fn check(&self) -> Result<(), super::Refused> {
        super::refused::limit(self.limit, SEARCH_LIMIT_MOST)?;
        let got = self.query.trim().chars().count();
        if (1..=QUERY_MOST_CHARS).contains(&got) {
            Ok(())
        } else {
            Err(super::Refused::Query { got })
        }
    }
}
