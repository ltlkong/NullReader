//! What a store's follower hears of its changes ([`Heard`]).

use tokio::sync::mpsc;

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
