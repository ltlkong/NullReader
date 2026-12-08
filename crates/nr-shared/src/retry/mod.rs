//! Trying again after a dependency failed, one way ([`until`]), and a pass run again and again,
//! each when the one before says the next is due, backing off while it fails ([`repeat`]).

use std::error::Error;
use std::future::Future;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::error::chain;
use crate::stores::BusError;
use crate::time::Clock;

/// The waits between tries of something whose dependency failed.
#[derive(Debug, Clone)]
pub struct Backoff {
    first: Duration,
    most: Duration,
    next: Duration,
}

impl Backoff {
    /// Waits that start at `first` and double up to `most`.
    pub const fn new(first: Duration, most: Duration) -> Self {
        Self {
            first,
            most,
            next: first,
        }
    }

    /// The wait before the next try.
    pub fn next_wait(&mut self) -> Duration {
        let base = self.next;
        self.next = (self.next * 2).min(self.most);
        jittered(base)
    }

    /// The dependency answered again: the next failure starts over.
    pub fn reset(&mut self) {
        self.next = self.first;
    }
}

/// `wait` less a random part of up to half of it.
fn jittered(wait: Duration) -> Duration {
    let half = wait / 2;
    let off = half.mul_f64(fastrand::f64());
    wait - off
}

/// What ends the tries of [`until`].
#[derive(Debug, Clone, Copy)]
pub enum Bound<'a> {
    /// Tried again while the wait before the next try ends before `at_ms` (unix ms, by `clock`).
    Before {
        /// The clock `at_ms` is read by.
        clock: Clock,
        /// When the tries end.
        at_ms: u64,
    },
    /// At most this many tries in all.
    Tries(u32),
    /// Tried again until `shutdown`, however long the dependency is away.
    Shutdown(&'a CancellationToken),
}

/// Try `op` until it succeeds or `bound` stops it, waiting per `backoff`.
///
/// # Errors
/// The last try's error, once `bound` ends the tries.
pub async fn until<T, E, F, Fut>(
    mut backoff: Backoff,
    bound: Bound<'_>,
    what: &str,
    mut op: F,
) -> Result<T, E>
where
    E: AsRef<dyn Error + Send + Sync + 'static>,
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let mut attempt: u32 = 0;
    loop {
        attempt += 1;
        let err = match op().await {
            Ok(done) => return Ok(done),
            Err(err) => err,
        };
        let wait = backoff.next_wait();
        let again = match bound {
            Bound::Before { clock, at_ms } => {
                clock.now_ms().saturating_add(wait.as_millis() as u64) < at_ms
            }
            Bound::Tries(most) => attempt < most,
            Bound::Shutdown(shutdown) => !shutdown.is_cancelled(),
        };
        if !again {
            return Err(err);
        }
        said(err.as_ref(), attempt, what);
        match bound {
            Bound::Shutdown(shutdown) => {
                tokio::select! {
                    () = shutdown.cancelled() => return Err(err),
                    () = tokio::time::sleep(wait) => {}
                }
            }
            Bound::Before { .. } | Bound::Tries(_) => tokio::time::sleep(wait).await,
        }
    }
}

/// Run `pass` until `shutdown`, each run when the run before says the next is due (unix ms, read by
/// `clock`).
pub async fn repeat<F, Fut, E>(
    clock: Clock,
    mut again: Backoff,
    shutdown: CancellationToken,
    what: &str,
    mut pass: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<u64, E>>,
    E: AsRef<dyn std::error::Error + Send + Sync + 'static>,
{
    loop {
        let next = match pass().await {
            Ok(next) => {
                again.reset();
                next
            }
            Err(err) => {
                let err = err.as_ref();
                if unreached(err) {
                    tracing::warn!(error = %chain(err), "{what} did not reach a store; trying again");
                } else {
                    tracing::error!(error = %chain(err), "{what} failed; trying again");
                }
                clock.now_ms() + again.next_wait().as_millis() as u64
            }
        };
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = clock.sleep_until_ms(next) => {}
        }
    }
}

/// A failure tried again, said: a store not reached as a warning, anything else as an error.
fn said(err: &(dyn Error + 'static), attempt: u32, what: &str) {
    let error = chain(err);
    if unreached(err) {
        tracing::warn!(%error, attempt, "{what} failed: not reached; trying again");
    } else {
        tracing::error!(%error, attempt, "{what} failed; trying again");
    }
}

/// Whether `err` is a store not reached.
pub fn unreached(err: &(dyn Error + 'static)) -> bool {
    std::iter::successors(Some(err), |&cause| cause.source()).any(|cause| {
        cause
            .downcast_ref::<BusError>()
            .is_some_and(BusError::is_unreached)
            || postgres_unreached(cause)
    })
}

/// Whether `cause` is Postgres not reached, as the records tell it.
#[cfg(any(test, feature = "postgres"))]
fn postgres_unreached(cause: &(dyn Error + 'static)) -> bool {
    cause
        .downcast_ref::<crate::records::Error>()
        .is_some_and(crate::records::Error::is_unreached)
}

#[cfg(not(any(test, feature = "postgres")))]
fn postgres_unreached(_: &(dyn Error + 'static)) -> bool {
    false
}

#[cfg(test)]
#[path = "../../tests/unit/retry/mod.rs"]
mod tests;
