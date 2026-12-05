//! Requests forwarded by the gateway.

pub(crate) mod capabilities;
mod country;
mod create;
pub(crate) mod parents;
mod spec;
mod wait;
pub(crate) mod waiters;

use std::sync::Arc;

use nr_shared::model::TaskId;
use nr_shared::proxy_pool::HeldSeeds;
use nr_shared::tasks::Tasks;

use self::waiters::{Waiter, Waiters};
use crate::config::Deadlines;
use crate::records::Records;

#[derive(Clone)]
pub(crate) struct RequestService {
    /// The tasks' records in Postgres.
    records: Arc<dyn Records>,
    /// The tasks' live data: a new task's, and a running task's state.
    tasks: Tasks,
    waiters: Arc<Waiters>,
    instance: Arc<str>,
    countries: Countries,
    /// The time each type of task is given (`planner.deadline_ms`).
    deadlines: Deadlines,
}

/// What the country of a task whose request names none is chosen by besides its URL (`country`).
#[derive(Clone, Debug)]
pub(crate) struct Countries {
    /// The healthy seeds, held in memory and followed.
    pub seeds: HeldSeeds,
    /// `proxies.use_local`: whether the `local` seed may carry a public site's traffic.
    pub use_local: bool,
    /// `planner.default_country`.
    pub default: Arc<str>,
}

impl RequestService {
    /// `instance` is this planner's (its reply channel's name).
    pub(crate) fn new(
        records: Arc<dyn Records>,
        tasks: Tasks,
        waiters: Arc<Waiters>,
        instance: String,
        countries: Countries,
        deadlines: Deadlines,
    ) -> Self {
        Self {
            records,
            tasks,
            waiters,
            instance: instance.into(),
            countries,
            deadlines,
        }
    }

    fn register(&self, id: TaskId) -> Waiter {
        self.waiters.register(id)
    }
}
