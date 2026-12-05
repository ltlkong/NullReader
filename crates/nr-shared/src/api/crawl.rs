//! The bodies of `POST /v1/crawl` and `POST /v1/map`, the bounds of their fields, and the check of
//! what needs nothing but the request ([`CrawlRequest::check`], [`MapRequest::check`]).

use serde::{Deserialize, Serialize};

#[cfg(feature = "server")]
use super::search::QUERY_MOST_CHARS;
use crate::model::{Format, SitemapUse};

/// The most pages a crawl may collect (`limit`).
pub const CRAWL_LIMIT_MOST: u32 = 1_000;
/// A crawl's `limit` when it gives none.
pub const CRAWL_LIMIT_DEFAULT: u32 = 10;
/// A crawl's `max_depth` when it gives none (it has no most).
pub const CRAWL_DEPTH_DEFAULT: u32 = 2;
/// The most addresses a map may list (`limit`).
pub const MAP_LIMIT_MOST: u32 = 100_000;
/// A map's `limit` when it gives none.
pub const MAP_LIMIT_DEFAULT: u32 = 5_000;
/// The most patterns a crawl's `include`, and its `exclude`, may hold.
pub const PATTERNS_MOST: usize = 50;
/// The most characters a crawl's pattern may have (and at least one).
pub const PATTERN_MOST_CHARS: usize = 1_000;
/// The most characters a map's `search` may have once trimmed (and at least one).
pub const SEARCH_MOST_CHARS: usize = 200;

/// Public request body of `POST /v1/crawl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(
    feature = "openapi",
    schema(example = json!({"url": "https://example.com/", "formats": ["markdown"]}))
)]
#[serde(deny_unknown_fields)]
pub struct CrawlRequest {
    /// The start page: an absolute http or https URL.
    #[cfg_attr(feature = "openapi", schema(example = "https://example.com/docs"))]
    pub url: String,
    /// What to produce for each page collected, as a scrape's `formats`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<String>))]
    pub formats: Vec<Format>,
    /// Wait for the crawl and answer with its pages.
    #[serde(default = "default_true")]
    #[cfg_attr(feature = "openapi", schema(default = true))]
    pub sync: bool,
    /// The country the crawl and every page of it runs in, as a scrape's `country`.
    #[cfg_attr(feature = "openapi", schema(example = "DE"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// The scope: this address and those below it by whole path segments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
    /// False, the default: the host `url` replied at, with or without `www.`.
    #[serde(default)]
    pub include_subdomains: bool,
    /// `include`, the default: the sitemaps' addresses beside the pages' links; `only`.
    #[serde(default)]
    pub sitemap: SitemapUse,
    /// The pages collected at most, from 1 to 1,000.
    #[serde(default = "default_crawl_limit")]
    #[cfg_attr(feature = "openapi", schema(default = 10))]
    pub limit: u32,
    /// How many links from `url` are followed, 0 being `url` alone.
    #[serde(default = "default_depth")]
    #[cfg_attr(feature = "openapi", schema(default = 2))]
    pub max_depth: u32,
    /// At most 50 regular expressions of 1 to 1,000 characters, matched against an address's path
    /// and query, unanchored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
    /// At most 50 regular expressions of 1 to 1,000 characters, as `include`'s.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    /// False, the default: the crawl keeps to the site's robots.txt, asked first.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(default = false))]
    pub ignore_robots: bool,
}

/// Public request body of `POST /v1/map`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(example = json!({"url": "https://example.com/"})))]
#[serde(deny_unknown_fields)]
pub struct MapRequest {
    /// The start page: an absolute http or https URL.
    #[cfg_attr(feature = "openapi", schema(example = "https://example.com/"))]
    pub url: String,
    /// Wait for the map and answer with its list.
    #[serde(default = "default_true")]
    #[cfg_attr(feature = "openapi", schema(default = true))]
    pub sync: bool,
    /// The country the map and every page of it runs in, as a scrape's `country`.
    #[cfg_attr(feature = "openapi", schema(example = "DE"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// The scope, as a crawl's `under`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
    /// As a crawl's `include_subdomains`.
    #[serde(default)]
    pub include_subdomains: bool,
    /// As a crawl's `sitemap`.
    #[serde(default)]
    pub sitemap: SitemapUse,
    /// The addresses listed at most, from 1 to 100,000. Defaults to 5,000.
    #[serde(default = "default_map_limit")]
    #[cfg_attr(feature = "openapi", schema(default = 5_000))]
    pub limit: u32,
    /// Only the addresses that hold it, in the address or in the link's words, case ignored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_crawl_limit() -> u32 {
    CRAWL_LIMIT_DEFAULT
}

fn default_depth() -> u32 {
    CRAWL_DEPTH_DEFAULT
}

fn default_map_limit() -> u32 {
    MAP_LIMIT_DEFAULT
}

/// What a crawl's, a map's or a search's request is refused for by its fields alone.
#[cfg(feature = "server")]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// `limit` out of its bounds: `invalid_limit`.
    #[error("limit must be between 1 and {most} (got {got})")]
    Limit {
        /// The most the request's type allows.
        most: u32,
        /// What it gave.
        got: u32,
    },
    /// `include` or `exclude` holds too many patterns: `invalid_patterns`.
    #[error("{field} holds {got} patterns, more than {PATTERNS_MOST}")]
    Patterns {
        /// `include` or `exclude`.
        field: &'static str,
        /// How many it holds.
        got: usize,
    },
    /// A pattern too short or too long: `invalid_patterns`.
    #[error("{field}[{index}] is {got} characters long, not 1 to {PATTERN_MOST_CHARS}")]
    PatternLength {
        /// `include` or `exclude`.
        field: &'static str,
        /// The pattern's place in it, from 0.
        index: usize,
        /// Its length in characters.
        got: usize,
    },
    /// `search` too short or too long once trimmed: `invalid_search`.
    #[error("search is {got} characters long once trimmed, not 1 to {SEARCH_MOST_CHARS}")]
    Search {
        /// Its length in characters, trimmed.
        got: usize,
    },
    /// A search's `query` too short or too long once trimmed: `invalid_query`.
    #[error("query is {got} characters long once trimmed, not 1 to {QUERY_MOST_CHARS}")]
    Query {
        /// Its length in characters, trimmed.
        got: usize,
    },
}

#[cfg(feature = "server")]
impl Refused {
    /// The API error's code.
    pub fn code(&self) -> &'static str {
        match self {
            Refused::Limit { .. } => "invalid_limit",
            Refused::Patterns { .. } | Refused::PatternLength { .. } => "invalid_patterns",
            Refused::Search { .. } => "invalid_search",
            Refused::Query { .. } => "invalid_query",
        }
    }
}

#[cfg(feature = "server")]
impl CrawlRequest {
    /// Its limit and patterns within their bounds.
    ///
    /// # Errors
    /// [`Refused`], the first field out of its bounds.
    pub fn check(&self) -> Result<(), Refused> {
        limit(self.limit, CRAWL_LIMIT_MOST)?;
        patterns("include", &self.include)?;
        patterns("exclude", &self.exclude)
    }
}

#[cfg(feature = "server")]
impl MapRequest {
    /// Its limit and search within their bounds.
    ///
    /// # Errors
    /// [`Refused`], the first field out of its bounds.
    pub fn check(&self) -> Result<(), Refused> {
        limit(self.limit, MAP_LIMIT_MOST)?;
        match &self.search {
            Some(search) => {
                let got = search.trim().chars().count();
                if (1..=SEARCH_MOST_CHARS).contains(&got) {
                    Ok(())
                } else {
                    Err(Refused::Search { got })
                }
            }
            None => Ok(()),
        }
    }
}

#[cfg(feature = "server")]
pub(super) fn limit(got: u32, most: u32) -> Result<(), Refused> {
    if (1..=most).contains(&got) {
        Ok(())
    } else {
        Err(Refused::Limit { most, got })
    }
}

#[cfg(feature = "server")]
fn patterns(field: &'static str, given: &[String]) -> Result<(), Refused> {
    if given.len() > PATTERNS_MOST {
        return Err(Refused::Patterns {
            field,
            got: given.len(),
        });
    }
    for (index, pattern) in given.iter().enumerate() {
        let got = pattern.chars().count();
        if !(1..=PATTERN_MOST_CHARS).contains(&got) {
            return Err(Refused::PatternLength { field, index, got });
        }
    }
    Ok(())
}
