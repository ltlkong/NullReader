//! Sessions of a proxy seed that was deleted or moved to another address leave the pool.

use std::sync::Arc;

use nr_shared::proxy_pool::{ProxyStore, SeedWritten};
use nr_shared::sched::TimetableStore;
use nr_shared::stores::Heard;
use nr_shared::time::Clock;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::services::proxy_pool::unchecked;
use crate::services::upkeep::Due;

/// Set the drop of each gone exit's sessions due in the upkeep `timetable` as this worker hears the
/// seed's write, until `shutdown`.
pub(super) fn spawn(
    timetable: Arc<dyn TimetableStore>,
    proxies: Arc<dyn ProxyStore>,
    clock: Clock,
    shutdown: CancellationToken,
) {
    let (tell, mut gone) = mpsc::unbounded_channel();
    let hear = Box::new(move |heard| {
        if let Heard::Change(written) = heard
            && let Some(seed) = exit_gone(written)
        {
            let _ = tell.send(seed);
        }
    });
    proxies.follow_seeds(shutdown, hear);
    tokio::spawn(async move {
        while let Some(seed) = gone.recv().await {
            let due = Due::ExitGone { seed };
            if let Err(err) = timetable.schedule_missing(&due, clock.now_ms()).await {
                tracing::error!(?due, error = %nr_shared::error::chain(&err), "the drop of a gone exit's sessions was not set due; they stay until they expire");
            }
        }
    });
}

/// The seed a write of the seeds says no longer goes out where its sessions were captured.
fn exit_gone(written: SeedWritten) -> Option<String> {
    match written {
        SeedWritten { id, state: None } if !id.is_empty() => Some(id),
        written => unchecked(written),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/sessions/exits.rs"]
mod tests;
