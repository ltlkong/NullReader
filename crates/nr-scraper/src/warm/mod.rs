//! Warm state an engine keeps between jobs and reports to the registry.

mod pool;
mod recent;
mod sweeper;

use nr_shared::model::WarmKey;

pub(crate) use pool::{WarmLimits, WarmPool};
pub(crate) use recent::RecentWarm;
pub(crate) use sweeper::spawn_sweeper;

/// `keys` in a fixed order, by origin and exit.
fn in_order(keys: &mut [WarmKey]) {
    keys.sort_by(|a, b| {
        let exit = |k: &WarmKey| {
            k.exit
                .as_ref()
                .map(|e| (e.proxy.id.clone(), e.proxy.url.clone()))
        };
        (&a.origin, exit(a)).cmp(&(&b.origin, exit(b)))
    });
}
