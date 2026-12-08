//! What a tool's adaptor fails with, and what an engine is not assembled for ([`ToolError`]).

use std::error::Error;

/// What a tool's adaptor could not do, or what an engine was not assembled for (`LightEngine::new`),
/// with why as its source when something it called said.
#[derive(Debug, thiserror::Error)]
#[error("{what}")]
pub struct ToolError {
    what: String,
    #[source]
    source: Option<Box<dyn Error + Send + Sync>>,
}

impl ToolError {
    /// `what` the adaptor could not do.
    pub fn new(what: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            source: None,
        }
    }

    /// `what` the adaptor could not do, because of `source`.
    pub fn because(
        what: impl Into<String>,
        source: impl Into<Box<dyn Error + Send + Sync>>,
    ) -> Self {
        Self {
            what: what.into(),
            source: Some(source.into()),
        }
    }
}
