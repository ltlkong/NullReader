use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::{Claimed, Handled, Picked, PoolStore, Work};
use crate::error::chain;
use crate::machine::Capacity;
use crate::stores::{self, BusError, Heard};
use crate::time::Clock;

/// How a picker claims: up to `max` (the second argument) open items, those tagged with the first
/// argument's tags first, then untagged ones, at the given unix ms, each with its work as the claim
/// read it.
pub type Claim<W> = Arc<
    dyn Fn(Vec<String>, usize, u64) -> BoxFuture<'static, Result<Vec<Claimed<W>>, BusError>>
        + Send
        + Sync,
>;

/// What a picker picks from, how much at once, and by which clock.
#[derive(Debug, Clone)]
pub struct PickerConfig {
    /// The name of the pool picked from (`TASKS`, `steps`, `parses`).
    pub pool: String,
    /// How many items this process works on at once, as its load moves it ([`crate::machine`]).
    pub capacity: Capacity,
    /// Where "now" is read: the time each item is claimed at.
    pub clock: Clock,
}

const DRAIN_TIMEOUT: Duration = Duration::from_secs(30);

/// Pick work from a pool until `shutdown`.
pub async fn pick<T, P, F, Fut>(
    pool: Arc<dyn PoolStore>,
    cfg: PickerConfig,
    claim: Claim<T>,
    prefer: P,
    shutdown: CancellationToken,
    handler: F,
) where
    T: Send + 'static,
    P: Fn() -> Vec<String> + Send + 'static,
    F: Fn(Picked<T>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Handled> + Send + 'static,
{
    let handler = Arc::new(handler);
    let capacity = cfg.capacity.clone();
    let mut moved = capacity.changes();
    let running = TaskTracker::new();
    let freed = Arc::new(tokio::sync::Notify::new());
    let (hear, mut announced) = stores::changes();
    pool.follow(&cfg.pool, shutdown.clone(), hear);
    let clock = cfg.clock;

    // Look at the pool on this pass.
    let mut look = false;
    // Work may be waiting that there was no room for.
    let mut owed = false;
    while !shutdown.is_cancelled() {
        let free = capacity.free();
        let claimed_at_ms = clock.now_ms();
        // A claim that failed leaves what was set unclaimed: it stays owed.
        let mut failed = false;
        let claimed = if !look {
            Vec::new()
        } else if free == 0 {
            owed = true;
            Vec::new()
        } else {
            match claim(prefer(), free, claimed_at_ms).await {
                Ok(items) => items,
                Err(err) => {
                    if err.is_unreached() {
                        tracing::warn!(pool = %cfg.pool, error = %chain(&err), "claiming from pool failed");
                    } else {
                        tracing::error!(pool = %cfg.pool, error = %chain(&err), "claiming from pool failed");
                    }
                    failed = true;
                    Vec::new()
                }
            }
        };

        let took_all_free = !claimed.is_empty() && claimed.len() == free;
        if look && free > 0 {
            owed = took_all_free || failed;
        }
        for item in claimed {
            let place = capacity.place().await;
            let (pool, name, handler, freed) = (
                pool.clone(),
                cfg.pool.clone(),
                handler.clone(),
                freed.clone(),
            );
            running.spawn(capacity.instrument(async move {
                let handled = match item.work {
                    Work::Read(work) => {
                        handler(Picked {
                            work,
                            claimed_at_ms,
                        })
                        .await
                    }
                    Work::Gone => {
                        tracing::warn!(pool = %name, id = %item.id, "a claimed item whose owner is gone is taken out");
                        Handled::Done
                    }
                    Work::Unread(why) => {
                        tracing::error!(pool = %name, id = %item.id, %why, "a claimed item's work does not read: it is taken out");
                        Handled::Done
                    }
                };
                if handled == Handled::Done
                    && let Err(err) = pool.complete(&name, &item.id).await
                {
                    if err.is_unreached() {
                        tracing::warn!(pool = %name, id = %item.id, error = %chain(&err), "completing item failed; it stays claimed");
                    } else {
                        tracing::error!(pool = %name, id = %item.id, error = %chain(&err), "completing item failed; it stays claimed");
                    }
                }
                drop(place);
                freed.notify_one();
            }));
        }
        // More may be waiting: look again right away while there is room.
        if took_all_free && capacity.free() > 0 {
            look = true;
            continue;
        }

        look = tokio::select! {
            () = shutdown.cancelled() => break,
            heard = announced.recv() => match heard {
                Some(Heard::Subscribed | Heard::Change(())) => true,
                // Until it is made again, nothing is heard.
                Some(Heard::Lost) => false,
                None => break,
            },
            () = freed.notified() => owed,
            // The picker holds the capacity: it is never dropped meanwhile.
            _ = moved.changed() => owed,
        };
    }

    running.close();
    if tokio::time::timeout(DRAIN_TIMEOUT, running.wait())
        .await
        .is_err()
    {
        tracing::warn!(pool = %cfg.pool, "shutdown drain timed out with handlers still running");
    }
}

#[cfg(test)]
#[path = "../../tests/unit/pool/picker.rs"]
mod tests;
