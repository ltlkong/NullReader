//! [`Follow`]: the one way a process keeps what it holds of a store current,
//! from the changes the store's writes publish ([`follow()`]).
//!
//! Each (re)subscription re-reads everything ([`Follow::read`], retried
//! until the store answers); in between, each change is applied as heard
//! ([`Follow::apply`]), including those heard during the read, in order.
//! Changes carry whole values, so replaying one is harmless. While
//! disconnected, the last read is served.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::bus::{BusError, Hear, Heard};
use crate::error::chain;
use crate::retry::Backoff;

/// Waits before what is held is read again after the store did not answer.
const READ_AGAIN: Backoff = Backoff::new(Duration::from_millis(250), Duration::from_secs(5));

/// What a process holds of a store, kept by the changes the store's writes publish.
pub trait Follow: Send + Sync + 'static {
    /// A change as the store's writes publish it.
    type Change: Send + 'static;

    /// Read what is held again, whole (or drop it, to be read as it is asked for).
    fn read(&self) -> impl Future<Output = Result<(), BusError>> + Send;

    /// A change heard, applied as it is heard (what takes time is done apart).
    fn apply(&self, change: Self::Change);

    /// The subscription was lost: nothing is heard until it is made again and what is held read
    /// whole.
    fn lost(&self) {}
}

/// Keep `held` by the changes the store hands what `follow` is given, until `shutdown`.
pub async fn follow<F: Follow>(
    held: F,
    follow: impl FnOnce(Hear<F::Change>),
    shutdown: CancellationToken,
) {
    let keeper = Arc::new(Keeper {
        held,
        state: Mutex::new(State::Waiting),
        reads: AtomicU64::new(0),
        read: Notify::new(),
        shutdown: shutdown.clone(),
    });
    let hears = keeper.clone();
    follow(Box::new(move |heard| hears.heard(heard)));
    loop {
        let read = keeper.read.notified();
        if matches!(*keeper.lock(), State::Live) {
            return;
        }
        tokio::select! {
            () = read => {}
            () = shutdown.cancelled() => return,
        }
    }
}

/// What keeps a holder.
struct Keeper<F: Follow> {
    held: F,
    state: Mutex<State<F::Change>>,
    /// Reads started: a read whose number is not the last is not kept.
    reads: AtomicU64,
    /// Told each time a read is done.
    read: Notify,
    shutdown: CancellationToken,
}

enum State<C> {
    /// Not subscribed yet: nothing is held.
    Waiting,
    /// Being read (read number), with the changes heard meanwhile.
    Reading(u64, Vec<C>),
    /// Kept by each change heard.
    Live,
}

impl<F: Follow> Keeper<F> {
    fn heard(self: &Arc<Self>, heard: Heard<F::Change>) {
        match heard {
            Heard::Subscribed => {
                let number = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
                *self.lock() = State::Reading(number, Vec::new());
                tokio::spawn(self.clone().read_whole(number));
            }
            Heard::Lost => self.held.lost(),
            Heard::Change(change) => {
                let mut state = self.lock();
                match &mut *state {
                    State::Waiting => {}
                    State::Reading(_, heard) => heard.push(change),
                    State::Live => self.held.apply(change),
                }
            }
        }
    }

    /// Read what is held whole, again until the store answers, then apply what was heard meanwhile.
    async fn read_whole(self: Arc<Self>, number: u64) {
        let mut again = READ_AGAIN;
        loop {
            match self.held.read().await {
                Ok(()) => {
                    let mut state = self.lock();
                    if let State::Reading(n, heard) = &mut *state
                        && *n == number
                    {
                        for change in std::mem::take(heard) {
                            self.held.apply(change);
                        }
                        *state = State::Live;
                        drop(state);
                        self.read.notify_waiters();
                    }
                    return;
                }
                Err(err) => {
                    if err.is_unreached() {
                        tracing::warn!(error = %chain(&err), "what is held of a store was not read; reading again");
                    } else {
                        tracing::error!(error = %chain(&err), "what is held of a store was not read; reading again");
                    }
                    tokio::select! {
                        () = self.shutdown.cancelled() => return,
                        () = tokio::time::sleep(again.next_wait()) => {}
                    }
                    if !matches!(&*self.lock(), State::Reading(n, _) if *n == number) {
                        return;
                    }
                }
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State<F::Change>> {
        self.state.lock().expect("state lock")
    }
}
