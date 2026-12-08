//! Picking tasks from the task pool, and deciding each: plan or end.

mod end;
mod parent;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use nr_shared::error::chain;
use nr_shared::machine::Capacity;
use nr_shared::model::{
    Failure, FailureReason, Plan, Route, StepRecord, TaskEnd, TaskSpec, TaskTypeSpec, WaitedOn,
};
use nr_shared::pool::{Handled, Picked};
use nr_shared::retry::{self, Backoff, Bound};
use nr_shared::tasks::cache::{self, StoredPage};
use nr_shared::tasks::decide::{self, Won};
use nr_shared::tasks::{Once, PickedTask, StepStart, TaskSnapshot, Tasks};
use tokio_util::sync::CancellationToken;
use tracing::Instrument;

use super::batch::BatchService;
use super::parent::Parents;
use super::parent::files::Files;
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
    source: Box<dyn std::error::Error + Send + Sync>,
}

impl PlanError {
    /// `what` could not be read, as `source` says.
    pub(crate) fn new(
        what: &'static str,
        source: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        Self {
            what,
            source: source.into(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Intake {
    tasks: Tasks,
    planner: Arc<dyn PlanSource>,
    /// Where a task's end is written, and a parent's children's rows.
    records: Arc<dyn Records>,
    /// The worker's storage, asked whether a stored page a cached route takes is still there.
    files: Arc<dyn Files>,
    /// The turns of crawls, maps, searches and batch scrapes.
    parents: Parents,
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
        files: Arc<dyn Files>,
        site_walk: SiteWalkService,
        search: SearchService,
        batch: BatchService,
    ) -> Self {
        Self {
            tasks,
            planner,
            records,
            files,
            parents: Parents::new(site_walk, search, batch),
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
        if matches!(spec.type_spec, TaskTypeSpec::Parse(_)) {
            return self.uploaded(task, now).await;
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
        if matches!(won, Some(Won::Parsing)) {
            self.tasks.release(spec.id, task.counters(), now).await?;
            return Ok(Handled::Removed);
        }
        if task.plan.is_some()
            && let Some((failure, why)) = decide::ended(task)
        {
            return Ok(self
                .end(task, &decide::failed(spec, failure, why, now))
                .await);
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
            Planned::Write { plan, from, stored } => {
                let now = self.tasks.clock().now_ms();
                // The cached route added asks whether its page is still there before anything is
                // written.
                let served = match &stored {
                    Some(page) => self.served(spec, &plan, from, page, now).await?,
                    None => None,
                };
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
                    // The planner runs the cached route: its step ends as a scraper's would.
                    if let Some(record) = served {
                        let start = StepStart {
                            spec: Some(spec.clone()),
                            plan: Some(plan),
                            canceled: false,
                            background: false,
                        };
                        self.tasks.step_finished(&start, &record, now).await?;
                    }
                }
                Ok(Handled::Removed)
            }
        }
    }

    /// The record of the cached route among the steps `plan` added (`plan.steps[from..]`), which
    /// takes `page`, at `now`: its page under the new ids when its files are still there, else
    /// failed `no_stored_page`.
    ///
    /// # Errors
    /// The worker could not say whether they are.
    async fn served(
        &self,
        spec: &TaskSpec,
        plan: &Plan,
        from: usize,
        page: &StoredPage,
        now: u64,
    ) -> anyhow::Result<Option<StepRecord>> {
        let Some(step) = plan.steps[from..]
            .iter()
            .find(|s| matches!(s.route, Route::Cached { .. }))
        else {
            return Ok(None);
        };
        let served = cache::served(page, spec.id, step.id, &plan.site, &step.work, now);
        // A task's files go together: one of them tells whether they are there.
        let present = match cache::checked_key(&served) {
            Some(key) => self.files.present(key).await.map_err(|e| {
                anyhow::Error::new(e).context(format!(
                    "whether the page stored by task {} is still there could not be read",
                    page.from.task_id
                ))
            })?,
            // It takes no file of the page: none can be gone.
            None => true,
        };
        if present {
            return Ok(Some(served));
        }
        let failure = Failure::new(
            FailureReason::NoStoredPage,
            format!(
                "the page step {} of task {} stored is gone: its task's files were removed",
                page.from.step_id, page.from.task_id
            ),
        );
        Ok(Some(cache::gone(
            page, spec.id, step.id, &plan.site, now, failure,
        )))
    }

    /// A parse task's turn: ended once its parses are recorded or at its deadline; else it waits
    /// for them, nothing to plan, and is let go unless handed back since it was read.
    async fn uploaded(&self, task: &TaskSnapshot, now: u64) -> anyhow::Result<Handled> {
        if let Won::Done(result) = decide::uploaded(task, now) {
            return Ok(self.end(task, &result).await);
        }
        if task.deadline_passed {
            let result = self.tasks.deadline_failure(task, now).await;
            return Ok(self.end(task, &result).await);
        }
        self.tasks
            .release(task.spec.id, task.counters(), now)
            .await?;
        Ok(Handled::Removed)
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
        let err = if matches!(
            task.spec.type_spec,
            TaskTypeSpec::Scrape | TaskTypeSpec::Parse(_)
        ) {
            err
        } else if retry::unreached(&*err) {
            let why = chain(&*err).to_string();
            return self.unreached(task, &why).await;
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

    /// Parent `task`, whose turns could not reach a store (`why`), let go as read, to be picked
    /// again at its next hand-back (a child's end, its pace, its deadline), or at once when it was
    /// handed back since; kept claimed when that write fails too, until its deadline offers it.
    async fn unreached(&self, task: &TaskSnapshot, why: &str) -> Handled {
        let task_id = task.spec.id;
        tracing::warn!(%task_id, error = %why, "its turn could not reach a store; left to be picked again");
        let now = self.tasks.clock().now_ms();
        match self.tasks.release(task_id, task.counters(), now).await {
            Ok(_) => Handled::Removed,
            Err(release) => {
                tracing::warn!(%task_id, error = %chain(&release), "letting it go failed; left claimed");
                Handled::Left
            }
        }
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
