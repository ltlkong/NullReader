use crate::judge::Unjudged;
/// Transport-level failure kinds.
pub use crate::judge::outcome::NetError;
use crate::judge::outcome::{self, Attempt, WentTo};
use nr_shared::error::chain;
use nr_shared::model::{Failure, FailureReason};

/// Why an engine or an adaptor could not do what a step asked.
#[derive(Debug, thiserror::Error)]
pub enum ScrapeError {
    /// The exchange failed on its way: whose failure it is, the judge says.
    #[error("{kind:?}: {message}")]
    Network {
        /// What broke.
        kind: NetError,
        /// What the client said of it.
        message: String,
        /// What it came of, as the tool told it, when it told.
        #[source]
        cause: Option<Box<dyn std::error::Error + Send + Sync>>,
    },
    /// The page went to a document the site answered with a status and nothing its tool shows.
    #[error("{message}")]
    WentTo {
        /// The status, and what the page was judged before it.
        went: Box<WentTo>,
        /// What the engine says of it.
        message: String,
        /// The document, as the tool told it failed.
        #[source]
        cause: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The scraper's own failure, which no reply or transport made.
    #[error("{}", .0.message)]
    Failed(Failure),
    /// The scraper's own tool failed doing `what`, for the reason its source tells.
    #[error("{what}")]
    Engine {
        /// What it was doing.
        what: String,
        /// Why it failed.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The page went to another document while it was read.
    #[error("the page went to another document while it was read ({0})")]
    Moved(String),
}

impl ScrapeError {
    /// The step's failure, for the attempt `at`.
    pub fn failure(self, at: Attempt) -> Failure {
        match self {
            ScrapeError::Network {
                kind,
                message,
                cause,
            } => {
                let message = match cause {
                    Some(cause) => format!("{message}: {}", chain(cause.as_ref())),
                    None => message,
                };
                outcome::network(kind, &message, at)
            }
            ScrapeError::WentTo {
                went,
                message,
                cause,
            } => {
                let mut failure = outcome::went_to(&went, at);
                failure.message =
                    format!("{message}: {}: {}", chain(cause.as_ref()), failure.message);
                failure
            }
            ScrapeError::Failed(failure) => failure,
            engine @ ScrapeError::Engine { .. } => {
                Failure::new(FailureReason::Engine, chain(&engine).to_string())
            }
            moved @ ScrapeError::Moved(_) => Failure::new(FailureReason::Engine, moved.to_string()),
        }
    }

    /// The transport failed as `kind`, the client saying `message`.
    pub fn network(kind: NetError, message: impl Into<String>) -> Self {
        ScrapeError::Network {
            kind,
            message: message.into(),
            cause: None,
        }
    }

    /// The transport failed as `kind`, the client saying `message`, because of `cause`.
    pub fn network_from(
        kind: NetError,
        message: impl Into<String>,
        cause: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        ScrapeError::Network {
            kind,
            message: message.into(),
            cause: Some(cause.into()),
        }
    }

    /// The page went to a document the site answered as `went` says and its tool showed its own
    /// error page for, the engine saying `message`, the tool telling `cause`.
    pub fn went_to(
        went: WentTo,
        message: impl Into<String>,
        cause: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        ScrapeError::WentTo {
            went: Box::new(went),
            message: message.into(),
            cause: cause.into(),
        }
    }

    /// The scraper's own tool failed doing `what` (not the site, not the network), because of
    /// `err`.
    pub fn engine(
        what: impl Into<String>,
        err: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        ScrapeError::Engine {
            what: what.into(),
            source: err.into(),
        }
    }
}

impl From<Failure> for ScrapeError {
    fn from(failure: Failure) -> Self {
        ScrapeError::Failed(failure)
    }
}

/// A document the judge could not judge: the failure it is ([`crate::judge::outcome::unjudged`]).
impl From<Unjudged> for ScrapeError {
    fn from(unjudged: Unjudged) -> Self {
        ScrapeError::Failed(outcome::unjudged(&unjudged))
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/interfaces/error/mod.rs"]
mod tests;
