//! Messaging between processes.

use tokio::sync::mpsc;

/// Why a store did not do what was asked: the failure of every storage interface.
#[derive(Debug, thiserror::Error)]
pub enum BusError {
    /// The store was not reached.
    #[error("the store was not reached")]
    Unreached(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// The store answered with an error: asking again would be refused again.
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

/// What a subscription to a store's changes hears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard<C> {
    /// The subscription is in place, the first time or again after it was lost, or a message heard
    /// on it did not read.
    Subscribed,
    /// The subscription's connection was lost: until the next [`Heard::Subscribed`] nothing is
    /// heard.
    Lost,
    /// A change a write of the store published.
    Change(C),
}

/// What hears a store's changes.
pub type Hear<C> = Box<dyn FnMut(Heard<C>) + Send>;

/// A store's changes as they are heard, in order.
pub type Changes<C> = mpsc::UnboundedReceiver<Heard<C>>;

/// A [`Hear`] whose changes are read from [`Changes`].
pub fn changes<C: Send + 'static>() -> (Hear<C>, Changes<C>) {
    let (tx, rx) = mpsc::unbounded_channel();
    (
        Box::new(move |heard| {
            let _ = tx.send(heard);
        }),
        rx,
    )
}
