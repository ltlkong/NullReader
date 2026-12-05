//! Timetables: what is due when, by name, with one runner ([`run`]).

mod store;

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use serde::{Serialize, de::DeserializeOwned};
use tokio_util::sync::CancellationToken;

use crate::bus::{self, BusError, Heard};
use crate::error::chain;
use crate::retry::{Backoff, unreached};
use crate::time::Clock;

pub use store::TimetableStore;

/// Why an entry's run failed, which decides what becomes of the entry.
#[derive(Debug, thiserror::Error)]
pub enum Failed {
    /// A store or service the run needs was not reached.
    #[error(transparent)]
    Unreached(Box<dyn std::error::Error + Send + Sync>),
    /// The run's own fault, which running it again would not mend.
    #[error(transparent)]
    Own(Box<dyn std::error::Error + Send + Sync>),
}

impl Failed {
    /// `err` as the storage layer tells it.
    pub fn of<E>(err: E) -> Self
    where
        E: AsRef<dyn std::error::Error + Send + Sync>
            + Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        if unreached(err.as_ref()) {
            Self::Unreached(err.into())
        } else {
            Self::Own(err.into())
        }
    }
}

impl From<BusError> for Failed {
    fn from(err: BusError) -> Self {
        Self::of(Box::<dyn std::error::Error + Send + Sync>::from(err))
    }
}

/// Entries taken at once.
const BATCH: usize = 256;
/// The wait before an entry whose run failed runs again, and before the timetable is read again
/// after it was not reached.
const AGAIN: Backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(60));

/// Run `timetable` until `shutdown`.
pub async fn run<T, F, Fut>(
    timetable: Arc<dyn TimetableStore>,
    clock: Clock,
    standing: Vec<T>,
    shutdown: CancellationToken,
    on_due: F,
) where
    T: Serialize + DeserializeOwned,
    F: Fn(T, u64) -> Fut,
    Fut: Future<Output = Result<(), Failed>>,
{
    let (hear, mut heard) = bus::changes();
    timetable.follow(shutdown.clone(), hear);
    let mut runner = Runner {
        timetable: timetable.as_ref(),
        clock,
        on_due,
        read_again: AGAIN,
        run_again: AGAIN,
    };
    let mut give_back = false;
    loop {
        if give_back {
            give_back = runner.give_back(&standing).await;
        }
        let mut next = runner.pass().await;
        if give_back {
            let soon = clock.now_ms() + runner.read_again.next_wait().as_millis() as u64;
            next = Some(next.map_or(soon, |next| next.min(soon)));
        }
        // Sleep until `next`, or until an entry earlier than it is added.
        loop {
            let sleep = async {
                match next {
                    Some(at) => clock.sleep_until_ms(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = sleep => break,
                notice = heard.recv() => match notice {
                    Some(Heard::Change(due_at_ms)) => {
                        if next.is_none_or(|next| due_at_ms < next) {
                            break;
                        }
                    }
                    Some(Heard::Subscribed) => {
                        give_back = true;
                        break;
                    }
                    // Read afresh once subscribed again.
                    Some(Heard::Lost) => {}
                    None => return,
                },
            }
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

struct Runner<'a, F> {
    timetable: &'a dyn TimetableStore,
    clock: Clock,
    on_due: F,
    read_again: Backoff,
    run_again: Backoff,
}

impl<F> Runner<'_, F> {
    /// Give back the `standing` entries that are missing, due now.
    async fn give_back<T: Serialize>(&mut self, standing: &[T]) -> bool {
        for entry in standing {
            let now = self.clock.now_ms();
            if let Err(err) = self.timetable.schedule_missing(entry, now).await {
                tracing::warn!(error = %chain(&err), "a standing timetable entry was not given back; trying again");
                return true;
            }
        }
        false
    }

    /// Run every entry due now; say when the next one is (`None`: none left), or, the timetable not
    /// reached, when to read it again.
    async fn pass<T, Fut>(&mut self) -> Option<u64>
    where
        T: DeserializeOwned,
        F: Fn(T, u64) -> Fut,
        Fut: Future<Output = Result<(), Failed>>,
    {
        match self.run_due().await {
            Ok(next) => {
                self.read_again.reset();
                next
            }
            Err(err @ BusError::Unreached(_)) => {
                tracing::warn!(error = %chain(&err), "a timetable was not read; trying again");
                Some(self.clock.now_ms() + self.read_again.next_wait().as_millis() as u64)
            }
            Err(err) => {
                tracing::error!(error = %chain(&err), "a timetable was not read; trying again");
                Some(self.clock.now_ms() + self.read_again.next_wait().as_millis() as u64)
            }
        }
    }

    async fn run_due<T, Fut>(&mut self) -> Result<Option<u64>, BusError>
    where
        T: DeserializeOwned,
        F: Fn(T, u64) -> Fut,
        Fut: Future<Output = Result<(), Failed>>,
    {
        loop {
            let now = self.clock.now_ms();
            let taken = self.timetable.take_due(now, BATCH).await?;
            if taken.is_empty() {
                return self.timetable.earliest().await;
            }
            let on_due = &self.on_due;
            let runs = taken
                .into_iter()
                .filter_map(|raw| match serde_json::from_str::<T>(&raw) {
                    Ok(entry) => Some(async move { (on_due(entry, now).await, raw) }),
                    Err(err) => {
                        tracing::error!(error = %chain(&err), entry = %raw, "a timetable entry that does not read is ended");
                        None
                    }
                });
            let mut failed = false;
            for (ran, raw) in futures::future::join_all(runs).await {
                match ran {
                    Ok(()) => {}
                    Err(Failed::Own(err)) => {
                        tracing::error!(error = %chain(&*err), entry = %raw, "a timetable entry failed for its own reason: it is ended");
                    }
                    Err(Failed::Unreached(err)) => {
                        failed = true;
                        let again =
                            self.clock.now_ms() + self.run_again.next_wait().as_millis() as u64;
                        tracing::warn!(error = %chain(&*err), entry = %raw, "a timetable entry did not reach what it needs; it runs again shortly");
                        if let Err(err) = self.timetable.add(&raw, again).await {
                            tracing::error!(error = %chain(&err), entry = %raw, "a failed timetable entry was not put back: it is lost");
                        }
                    }
                }
            }
            if !failed {
                self.run_again.reset();
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/support/sched/memory.rs"]
mod memory;
#[cfg(test)]
pub use memory::MemoryTimetableStore;
#[cfg(test)]
#[path = "../../tests/unit/sched/mod.rs"]
mod tests;
