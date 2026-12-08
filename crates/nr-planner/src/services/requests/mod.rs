//! Requests forwarded by the gateway.

pub(crate) mod capabilities;
pub(crate) mod country;
mod create;
pub(crate) mod form;
pub(crate) mod parents;
mod spec;
mod upload;
mod wait;
pub(crate) mod waiters;

use std::sync::Arc;

use nr_shared::model::{Country, CountryChoice, TaskId};
use nr_shared::proxy_pool::HeldSeeds;
use nr_shared::proxy_pool::choice::{self, Exits, ProxyPool};
use nr_shared::stores::BusError;
use nr_shared::tasks::Tasks;
use url::Url;

pub(crate) use self::create::Created;
use self::waiters::{Waiter, Waiters};
use crate::helpers::validation::Limits;
use crate::records::Records;
use crate::services::parent::files::Files;

#[derive(Clone)]
pub(crate) struct RequestService {
    /// The tasks' records in Postgres.
    records: Arc<dyn Records>,
    /// The tasks' live data: a new task's, and a running task's state.
    tasks: Tasks,
    waiters: Arc<Waiters>,
    instance: Arc<str>,
    countries: Countries,
    /// The time each type of task is given (`planner.deadline_ms`), and the oldest stored page a
    /// scrape that names none takes (`planner.default_max_age_ms`).
    limits: Limits,
    /// Where an uploaded file is stored (the worker's storage).
    files: Arc<dyn Files>,
}

/// What the country of a task whose request names none is chosen by besides its URL (`country`).
#[derive(Clone, Debug)]
pub(crate) struct Countries {
    /// The healthy seeds, held in memory and followed.
    pub seeds: HeldSeeds,
    /// `proxies.use_local`: whether the `local` seed may carry a public site's traffic.
    pub use_local: bool,
    /// `planner.default_country`.
    pub default: Country,
}

impl Countries {
    /// Whether an exit that a task of `origin` may go out through serves a country's market now,
    /// read of the healthy seeds held.
    ///
    /// # Errors
    /// The healthy seeds are not held yet and cannot be read.
    pub(crate) async fn served(&self, origin: &str) -> Result<impl Fn(Country) -> bool, BusError> {
        let healthy = self.seeds.ranked().await?;
        let exits = Exits::to(origin, self.use_local);
        Ok(move |country| choice::serves(ProxyPool::serving(&healthy, exits), country))
    }

    /// The country of a task for `url`, of `origin`, whose request named `named` (none: it named
    /// none), and how it was chosen ([`country::choose`]).
    ///
    /// # Errors
    /// As [`Countries::served`].
    pub(crate) async fn choose(
        &self,
        origin: &str,
        url: &Url,
        named: Option<Country>,
    ) -> Result<(Country, CountryChoice), BusError> {
        let serves = self.served(origin).await?;
        let host = url.host_str().unwrap_or_default();
        Ok(country::choose(
            host,
            url.path(),
            named,
            serves,
            self.default,
        ))
    }
}

impl RequestService {
    /// `instance` is this planner's (its reply channel's name).
    pub(crate) fn new(
        records: Arc<dyn Records>,
        tasks: Tasks,
        waiters: Arc<Waiters>,
        instance: String,
        countries: Countries,
        limits: Limits,
        files: Arc<dyn Files>,
    ) -> Self {
        Self {
            records,
            tasks,
            waiters,
            instance: instance.into(),
            countries,
            limits,
            files,
        }
    }

    fn register(&self, id: TaskId) -> Waiter {
        self.waiters.register(id)
    }
}
