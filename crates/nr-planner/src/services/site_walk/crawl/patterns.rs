//! A crawl's `include` and `exclude`.

use regex::Regex;
use url::{Position, Url};

/// A pattern that does not compile: which, and why.
#[derive(Debug, thiserror::Error)]
#[error("{field}[{index}] does not compile")]
pub(crate) struct PatternError {
    /// `include` or `exclude`.
    pub field: &'static str,
    /// Its place in the list, from 0.
    pub index: usize,
    #[source]
    pub source: regex::Error,
}

/// A crawl's patterns, compiled.
#[derive(Debug, Clone, Default)]
pub(crate) struct Patterns {
    include: Vec<Regex>,
    exclude: Vec<Regex>,
}

impl Patterns {
    /// Compiles `include` and `exclude`.
    ///
    /// # Errors
    /// [`PatternError`], the first that does not compile.
    pub(crate) fn compile(include: &[String], exclude: &[String]) -> Result<Self, PatternError> {
        Ok(Self {
            include: compiled("include", include)?,
            exclude: compiled("exclude", exclude)?,
        })
    }

    /// Whether the crawl follows `url`, by its path and query.
    pub(crate) fn follows(&self, url: &Url) -> bool {
        let tested = &url[Position::BeforePath..Position::AfterQuery];
        !self.exclude.iter().any(|one| one.is_match(tested))
            && (self.include.is_empty() || self.include.iter().any(|one| one.is_match(tested)))
    }
}

fn compiled(field: &'static str, patterns: &[String]) -> Result<Vec<Regex>, PatternError> {
    patterns
        .iter()
        .enumerate()
        .map(|(index, pattern)| {
            Regex::new(pattern).map_err(|source| PatternError {
                field,
                index,
                source,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../../tests/unit/services/site_walk/crawl/patterns.rs"]
mod tests;
