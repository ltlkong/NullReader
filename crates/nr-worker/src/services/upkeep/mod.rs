//! The worker's upkeep timetable ([`TIMETABLE`]), run by
//! [`nr_shared::sched::run`], each entry by one worker:
//!
//! * [`Due::ProxyCheck`]: check every seed ([`ProxyPool::check_all`]) every
//!   [`CHECK_EVERY_MS`].
//! * [`Due::NewSeed`]: check a new or moved seed at once
//!   ([`ProxyPool::check_new`]).
//! * [`Due::ExitGone`]: drop sessions of a deleted or moved seed
//!   ([`SessionStore::exit_gone`]), retried until done.
//! * [`Due::CleanUp`]: each UTC day, delete by-day keys past keeping
//!   ([`clean_up`]): leftover session bundles and old resource bodies.
//!
//! `ProxyCheck` and `CleanUp` are standing entries: re-added when missing and
//! rescheduled before they run, so a failure does not lose them. Every entry
//! is held while it runs ([`Taking::Held`], [`HELD_MS`]): one whose worker
//! stopped mid-run runs again, in any worker, when its hold ends (owner,
//! 2026-12-06).

use std::sync::Arc;

use nr_shared::resources::BODY_KEPT_DAYS;
use nr_shared::sched::{self, Failed, Taking, TimetableStore};
use nr_shared::sessions::{KEPT_AT_MOST_MS, SessionStore};
use nr_shared::storage::key::{RESOURCE_PREFIX, SESSION_PREFIX};
use nr_shared::time::{self, Clock};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::proxy_pool::{CHECK_EVERY_MS, ProxyPool, Unchecked};
use super::storage::{self, StorageService};

/// The name of the worker's upkeep timetable.
pub(crate) const TIMETABLE: &str = "upkeep";

/// How long a run holds its entry: past it, a run cut short runs again. Longer than a run of any
/// entry that is not set due again before it runs (a new seed's check, a gone exit's drop).
const HELD_MS: u64 = 60_000;

/// An entry of the upkeep timetable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Due {
    ProxyCheck,
    NewSeed { id: String },
    CleanUp,
    ExitGone { seed: String },
}

impl Due {
    /// When it is due again after it ran at `now_ms`.
    fn next(&self, now_ms: u64) -> Option<u64> {
        match self {
            Due::ProxyCheck => Some(now_ms + CHECK_EVERY_MS),
            Due::NewSeed { .. } | Due::ExitGone { .. } => None,
            Due::CleanUp => Some(time::day_start_ms(time::day_of(now_ms) + 1)),
        }
    }
}

#[derive(Clone)]
struct Upkeep {
    timetable: Arc<dyn TimetableStore>,
    storage: StorageService,
    proxies: ProxyPool,
    /// Where a gone exit's sessions are dropped.
    sessions: Arc<dyn SessionStore>,
}

/// Run the upkeep timetable until `shutdown`.
pub(crate) fn spawn(
    timetable: Arc<dyn TimetableStore>,
    storage: StorageService,
    proxies: ProxyPool,
    sessions: Arc<dyn SessionStore>,
    clock: Clock,
    shutdown: CancellationToken,
) {
    let upkeep = Upkeep {
        timetable: timetable.clone(),
        storage,
        proxies: proxies.clone(),
        sessions,
    };
    follow_new_seeds(proxies, timetable.clone(), clock, shutdown.clone());
    tokio::spawn(sched::run(
        timetable,
        clock,
        Taking::Held { lease_ms: HELD_MS },
        vec![Due::ProxyCheck, Due::CleanUp],
        shutdown,
        move |due: Due, now| {
            let upkeep = upkeep.clone();
            async move { upkeep.run(due, now).await }
        },
    ));
}

/// Set a new seed's check due at once as this worker hears the seed written unchecked, until
/// `shutdown`; and, each time its subscription is in place, every seed stored unchecked then,
/// written before it or while it was lost (a fresh stack's seed file, loaded as the worker starts).
fn follow_new_seeds(
    proxies: ProxyPool,
    timetable: Arc<dyn TimetableStore>,
    clock: Clock,
    shutdown: CancellationToken,
) {
    let (tell, mut heard) = mpsc::unbounded_channel();
    proxies.follow_unchecked(shutdown, move |one| {
        let _ = tell.send(one);
    });
    tokio::spawn(async move {
        while let Some(one) = heard.recv().await {
            let ids = match one {
                Unchecked::Written(id) => vec![id],
                Unchecked::Subscribed => match proxies.unchecked_now().await {
                    Ok(ids) => ids,
                    Err(err) => {
                        tracing::warn!(error = %nr_shared::error::chain(&err), "the proxy seeds stored unchecked were not read; the next round checks them");
                        continue;
                    }
                },
            };
            for id in ids {
                let due = Due::NewSeed { id };
                if let Err(err) = timetable.schedule_missing(&due, clock.now_ms()).await {
                    tracing::warn!(?due, error = %nr_shared::error::chain(&err), "a new proxy seed's check was not set; the next round checks it");
                }
            }
        }
    });
}

impl Upkeep {
    async fn run(&self, due: Due, now_ms: u64) -> Result<(), Failed> {
        // A standing entry's next time is set before it runs.
        if let Some(at) = due.next(now_ms) {
            self.timetable.schedule(&due, at).await?;
        }
        match &due {
            Due::ProxyCheck => Ok(self.proxies.check_all().await?),
            Due::NewSeed { id } => Ok(self.proxies.check_new(id).await?),
            Due::CleanUp => {
                let deleted = clean_up(&self.storage, now_ms)
                    .await
                    .map_err(storage::failed)?;
                if deleted > 0 {
                    tracing::info!(
                        deleted,
                        "session bundles and stored resources of days past keeping deleted"
                    );
                }
                Ok(())
            }
            Due::ExitGone { seed } => {
                let gone = self.sessions.exit_gone(seed).await?;
                if gone > 0 {
                    tracing::info!(seed, gone, "sessions left the pool with their seed's exit");
                }
                Ok(())
            }
        }
    }
}

/// Delete what is kept by the day in its key and past keeping at `now_ms`.
async fn clean_up(storage: &StorageService, now_ms: u64) -> anyhow::Result<usize> {
    let bundles_from = time::day_of(now_ms.saturating_sub(KEPT_AT_MOST_MS)).saturating_sub(1);
    let bodies_from = time::day_of(now_ms).saturating_sub(BODY_KEPT_DAYS);
    Ok(storage
        .delete_days_before(SESSION_PREFIX, bundles_from)
        .await?
        + storage
            .delete_days_before(RESOURCE_PREFIX, bodies_from)
            .await?)
}

#[cfg(test)]
#[path = "../../../tests/unit/services/upkeep/mod.rs"]
mod tests;
