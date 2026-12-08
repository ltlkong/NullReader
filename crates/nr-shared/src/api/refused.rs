//! What a request is refused for by its fields alone ([`Refused`]), and the bounds every request
//! with a limit or a time is checked by ([`limit`], [`timeout`]).

use super::LONGEST_DEADLINE_MS;
use super::batch::BATCH_URLS_MOST;
use super::crawl::{PATTERN_MOST_CHARS, PATTERNS_MOST, SEARCH_MOST_CHARS};
use super::search::QUERY_MOST_CHARS;

/// What a request is refused for by its fields alone.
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
    /// `timeout_ms` out of its bounds: `invalid_timeout`.
    #[error("timeout_ms must be between 1 and {LONGEST_DEADLINE_MS} (got {got})")]
    Timeout {
        /// What it gave.
        got: u64,
    },
    /// A batch's `urls` holds none, or more than its most: `invalid_urls`.
    #[error("urls holds {got} addresses, not 1 to {BATCH_URLS_MOST}")]
    Urls {
        /// How many it holds.
        got: usize,
    },
}

impl Refused {
    /// The API error's code.
    pub fn code(&self) -> &'static str {
        match self {
            Refused::Limit { .. } => "invalid_limit",
            Refused::Patterns { .. } | Refused::PatternLength { .. } => "invalid_patterns",
            Refused::Search { .. } => "invalid_search",
            Refused::Query { .. } => "invalid_query",
            Refused::Timeout { .. } => "invalid_timeout",
            Refused::Urls { .. } => "invalid_urls",
        }
    }
}

pub(super) fn limit(got: u32, most: u32) -> Result<(), Refused> {
    if (1..=most).contains(&got) {
        Ok(())
    } else {
        Err(Refused::Limit { most, got })
    }
}

/// A parent's `timeout_ms`, when given, from 1 to [`LONGEST_DEADLINE_MS`].
pub(super) fn timeout(given: Option<u64>) -> Result<(), Refused> {
    match given {
        Some(got) if !(1..=LONGEST_DEADLINE_MS).contains(&got) => Err(Refused::Timeout { got }),
        _ => Ok(()),
    }
}
