//! The hot path: one Postgres insert, then one Valkey write. The country is
//! chosen first (`spec`) and the deadline set by type
//! (`planner.deadline_ms`).
//!
//! Ordering, and why:
//! 1. Register the waiter first: the task may finish as soon as it is
//!    pooled, and pub/sub does not buffer.
//! 2. Write the Postgres row before Valkey: the end is an `UPDATE` of the
//!    `todo` row, which must exist.
//! 3. One atomic Valkey write (`Tasks::create`): live hash, pool item and
//!    deadline. A task is never live without its deadline.
//!
//! If the Valkey write fails the caller gets 503 and the `todo` row is ended
//! by the worker's sweep.

use nr_shared::model::TaskId;
use nr_shared::proxy_pool::choice::{self, Exits, ProxyPool};

use super::waiters::Waiter;
use super::{RequestService, spec};
use crate::helpers::validation::ValidRequest;
use nr_shared::http::ApiError;

pub(crate) struct Created {
    pub id: TaskId,
    pub deadline_at_ms: u64,
    /// Present for sync requests.
    pub waiter: Option<Waiter>,
}

impl RequestService {
    pub(crate) async fn create(&self, req: ValidRequest) -> Result<Created, ApiError> {
        let clock = self.tasks.clock();
        let id = clock.new_id();
        let now = clock.now_ms();
        // Held, so no round trip: the countries the exits serve now.
        let countries = &self.countries;
        let healthy = countries.seeds.ranked().await?;
        let exits = Exits::to(&req.url.origin, countries.use_local);
        let serves = |country: &str| choice::serves(ProxyPool::serving(&healthy, exits), country);
        let spec = spec::build(
            id,
            req,
            now,
            &self.deadlines,
            &self.instance,
            serves,
            &countries.default,
        );
        let deadline_at_ms = spec.deadline_at_ms;
        // Dropped (and thereby unregistered) on any early return below.
        let waiter = spec.reply_to.is_some().then(|| self.register(id));
        self.records.insert(&spec).await?;
        self.tasks.create(&spec, now).await?;
        tracing::debug!(task_id = %id, "task created");
        Ok(Created {
            id,
            deadline_at_ms,
            waiter,
        })
    }
}
