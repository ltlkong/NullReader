//! Warm state an engine keeps between jobs and reports to the registry.

mod kept;
mod pool;

use std::sync::{Arc, Weak};

use nr_shared::model::WarmKey;
use tokio::sync::Notify;
use tokio::time::Instant;

pub(crate) use kept::Kept;
pub(crate) use pool::{WarmLimits, WarmPool};

/// `keys` in a fixed order, by what tells them apart ([`WarmKey::id`]).
fn in_order(keys: &mut [WarmKey]) {
    keys.sort_by(|a, b| a.id().cmp(&b.id()));
}

/// Warm state whose entries expire: what the sweeper needs of it.
pub(crate) trait Expiring: Send + Sync + 'static {
    /// When its next entry expires, if it holds any.
    fn next_expiry(&self) -> Option<Instant>;
    /// Drop what expired.
    fn sweep(&self);
    /// Notified when an entry is added to the state while it held none.
    fn filled(&self) -> Arc<Notify>;
}

/// Drop the state's expired entries when the earliest of them expires, until the state is dropped
/// ([`nr_shared::time::until_or_told`]).
pub(crate) fn spawn_sweeper<S: Expiring>(state: Weak<S>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let (filled, next) = {
                let Some(state) = state.upgrade() else { return };
                (state.filled(), state.next_expiry())
            };
            // Until the earliest parked page expires, a due time and no page's readiness,
            // or an entry is added.
            nr_shared::time::until_or_told(next, &filled).await;
            let Some(state) = state.upgrade() else { return };
            state.sweep();
        }
    })
}

#[cfg(test)]
include!("../../tests/support/warm/mod.rs");
