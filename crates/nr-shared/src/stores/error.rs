//! The failure of every storage interface ([`BusError`]).

/// Why a store did not do what was asked: the failure of every storage interface.
#[derive(Debug, thiserror::Error)]
pub enum BusError {
    /// The store was not reached.
    #[error("the store was not reached")]
    Unreached(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// The store answered with an error, or the write was refused before it was sent: asking
    /// again would be refused again.
    #[error("the store refused the command")]
    Refused(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// A value could not be written as JSON (or JSON read, where no key is named).
    #[error("a value could not be written or read as JSON")]
    Encode(#[from] serde_json::Error),
    /// What the store holds under `key` is not what it should be.
    #[error("decode {key}: {what}")]
    Decode {
        /// The key read.
        key: String,
        /// What is wrong with what it holds.
        what: String,
        /// The error its reading failed with, when one said why.
        #[source]
        source: Option<Box<dyn std::error::Error + Send + Sync>>,
    },
}

impl BusError {
    /// Whether the store was not reached ([`BusError::Unreached`]).
    pub fn is_unreached(&self) -> bool {
        matches!(self, Self::Unreached(_))
    }
}
