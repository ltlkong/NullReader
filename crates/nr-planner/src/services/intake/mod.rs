//! Picking tasks from the task pool, and deciding each: plan or end.

mod end;
mod parent;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use nr_shared::bus::BusError;
use nr_shared::error::chain;
use nr_shared::machine::Capacity;
use nr_shared::model::{Failure, FailureReason, TaskEnd, TaskSpec, TaskTypeSpec, WaitedOn};
use nr_shared::pool::{Handled, Picked};
use nr_shared::retry::{self, Backoff, Bound};
use nr_shared::tasks::decide::{self, Won};
use nr_shared::tasks::{Once, PickedTask, TaskSnapshot, Tasks};
use tokio_util::sync::CancellationToken;
use tracing::Instrument;

use super::planning::Planned;
use super::search::SearchService;
use super::site_walk::SiteWalkService;
use crate::records::Records;

/// Tries of a task's planning before it fails, and the waits between them.
const TRIES: u32 = 3;
const AGAIN_AFTER: Backoff = Backoff::new(Duration::from_millis(50), Duration::from_millis(200));

/// What plans a picked task: `task` is the task as read whole, for one planned before.
#[async_trait]
pub(crate) trait PlanSource: Send + Sync {
    async fn plan(
        &self,
        spec: &TaskSpec,
        task: Option<&TaskSnapshot>,
    ) -> Result<Planned, PlanError>;

    /// Hear `task`, as this planner set it to end, once.
    fn ended(&self, task: &TaskSnapshot);
}

/// A store the planning reads that could not be read: `what` it was, and the store's error.
#[derive(Debug, thiserror::Error)]
#[error("{what}")]
pub(crate) struct PlanError {
    what: &'static str,
    #[source]
    source: BusError,
}

impl PlanError {
    /// `what` could not be read, as `source` says.
    pub(crate) fn new(what: &'static str, source: BusError) -> Self {
        Self { what, source }
    }
}

#[derive(Clone)]
pub(crate) struct Intake {
    tasks: Tasks,
    planner: Arc<dyn PlanSource>,
    /// Where a task's end is written, and a parent's children's rows.
    records: Arc<dyn Records>,
    /// The turns of crawls and maps.
    site_walk: SiteWalkService,
    /// The turns of searches.
    search: SearchService,
}

impl std::fmt::Debug for Intake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Intake")
            .field("tasks", &self.tasks)
            .finish_non_exhaustive()
    }
}

impl Intake {
    pub(crate) fn new(
        tasks: Tasks,
        planner: Arc<dyn PlanSource>,
        records: Arc<dyn Records>,
        site_walk: SiteWalkService,
        search: SearchService,
    ) -> Self {
        Self {
            tasks,
            planner,
            records,
            site_walk,
            search,
        }
    }

    /// Decide what one picked task comes to, and settle the pick.
    pub(crate) async fn handle(&self, picked: &PickedTask) -> anyhow::Result<Handled> {
        let Some(task) = &picked.task else {
            tracing::debug!(task_id = %picked.id, "picked a task that is gone");
            return Ok(Handled::Done);
        };
        let spec = &task.spec;
        let now = self.tasks.clock().now_ms();
        if let Some(result) = &task.result {
            tracing::debug!(task_id = %spec.id, "set to end before; storing it");
            return Ok(self.end(task, result).await);
        }
        if let Some(leader) = task.leader {
            if self.tasks.status(leader).await?.is_some() {
                tracing::debug!(task_id = %spec.id, %leader, "a follower whose leader is open");
                return Ok(Handled::Done);
            }
            let failure = decide::leader_lost(leader);
            let result = decide::failed(spec, failure, TaskEnd::LeaderLost, now);
            return Ok(self.end(task, &result).await);
        }
        if !matches!(spec.type_spec, TaskTypeSpec::Scrape) {
            return self.parent(task).await;
        }
        let won = decide::won(task, now);
        if let Some(Won::Done(result)) = &won {
            return Ok(self.end(task, result).await);
        }
        if task.deadline_passed {
            let result = self.tasks.deadline_failure(task, now).await;
            return Ok(self.end(task, &result).await);
        }
        if let Some(plan) = &task.plan {
            if matches!(won, Some(Won::Parsing)) {
                self.tasks
                    .planned(spec, plan, plan.steps.len(), task.counters(), now)
                    .await?;
                return Ok(Handled::Removed);
            }
            if let Some((failure, why)) = decide::ended(task) {
                return Ok(self
                    .end(task, &decide::failed(spec, failure, why, now))
                    .await);
            }
        }
        // A task not planned yet has no route to read.
        let read = task.plan.is_some().then_some(task);
        match self.planner.plan(spec, read).await? {
            Planned::Fail(failure, why) => {
                let now = self.tasks.clock().now_ms();
                Ok(self
                    .end(task, &decide::failed(spec, failure, why, now))
                    .await)
            }
            Planned::Deadline => {
                let now = self.tasks.clock().now_ms();
                let result = self.tasks.deadline_failure(task, now).await;
                Ok(self.end(task, &result).await)
            }
            Planned::Write { plan, from } => {
                let now = self.tasks.clock().now_ms();
                let once = self
                    .tasks
                    .planned(spec, &plan, from, task.counters(), now)
                    .await?;
                if once == Once::Now {
                    let added: Vec<&str> = plan.steps[from..]
                        .iter()
                        .map(|s| s.scraper.as_str())
                        .collect();
                    tracing::info!(
                        task_id = %spec.id,
                        origin = %plan.site.origin,
                        template = plan.site.template.as_deref(),
                        added = %added.join(", "),
                        heard = plan.heard.len(),
                        "planned"
                    );
                }
                Ok(Handled::Removed)
            }
        }
    }

    /// Settle one picked task, trying again a few times.
    pub(crate) async fn settle(&self, picked: PickedTask) -> Handled {
        let task_id = picked.id;
        let span = tracing::error_span!("settle", %task_id);
        let planned = retry::until(AGAIN_AFTER, Bound::Tries(TRIES), "planning", || {
            self.handle(&picked)
        })
        .instrument(span)
        .await;
        let err = match planned {
            Ok(handled) => return handled,
            Err(err) => err,
        };
        // An error comes only from a task read whole.
        let Some(task) = &picked.task else {
            return Handled::Done;
        };
        let err = if matches!(task.spec.type_spec, TaskTypeSpec::Scrape) {
            err
        } else {
            let why = chain(&*err).to_string();
            tracing::error!(%task_id, error = %why, "its turn failed; closing it with what it got");
            match self.cut(task, &why).await {
                Ok(handled) => return handled,
                Err(closing) => closing.context(format!("{why}; then its closing")),
            }
        };
        tracing::error!(%task_id, error = %chain(&*err), "planning failed; failing the task");
        let failure = Failure::new(
            FailureReason::Unavailable,
            format!("the planner could not plan it: {}", chain(&*err)),
        )
        .waiting_on(WaitedOn::Planner);
        let now = self.tasks.clock().now_ms();
        self.end(
            task,
            &decide::failed(&task.spec, failure, TaskEnd::Unplanned, now),
        )
        .await
    }
}

/// Pick tasks and settle each until shutdown, `capacity` at a time (as the planner's load moves
/// it).
pub(crate) async fn run(intake: Intake, capacity: Capacity, shutdown: CancellationToken) {
    let tasks = intake.tasks.clone();
    tasks
        .pick_tasks(capacity, shutdown, move |picked: Picked<PickedTask>| {
            let intake = intake.clone();
            async move { intake.settle(picked.work).await }
        })
        .await;
}

#[cfg(test)]
#[path = "../../../tests/unit/services/intake/mod.rs"]
mod tests;
