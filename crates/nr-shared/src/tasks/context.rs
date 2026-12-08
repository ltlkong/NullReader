//! What a producer (a scraper or a parser) reads of its task, by the standard producer contract
//! ([`crate::producer`]).

use crate::model::{Action, Format, Plan, Selectors, SiteKeys, StepId, TaskId, TaskSpec};
use crate::producer::Assignment;

/// What a step reads of its task before it works.
#[derive(Debug, Clone, Default)]
pub struct StepStart {
    /// `None` once the task is gone, and for a background step, which has no task.
    pub spec: Option<TaskSpec>,
    /// The task's plan, once the planner set it.
    pub plan: Option<Plan>,
    /// The step was cancelled before it started.
    pub canceled: bool,
    /// The step is a background job, of no task.
    pub background: bool,
}

impl StepStart {
    /// The context of step `step` of task `task`, as it starts.
    ///
    /// # Errors
    /// [`ContextError::Canceled`] when the step was cancelled before it started.
    pub fn context(&self, task: TaskId, step: StepId) -> Result<TaskContext, ContextError> {
        if self.canceled {
            return Err(ContextError::Canceled(task, step));
        }
        let spec = self.spec.as_ref().ok_or(ContextError::Gone(task))?;
        Ok(TaskContext::new(spec, self.plan.clone()))
    }
}

/// What the user requested of a task, read by every producer the same way.
#[derive(Debug, Clone)]
pub struct TaskContext {
    /// The formats requested, in request order.
    pub formats: Vec<Format>,
    /// The values the request reads off its page, by name: its selectors.
    pub selectors: Selectors,
    /// The request's actions, whose captures its selectors may read.
    pub actions: Vec<Action>,
    /// The address the task fetches (normalized): the one its plan's template was matched to; none
    /// for a file uploaded to be parsed, which has no address.
    pub url: Option<String>,
    /// The task's plan, once the planner set it: which scraper kind runs each step.
    plan: Option<Plan>,
}

/// Why a step has no context to work by.
#[derive(Debug, thiserror::Error)]
pub enum ContextError {
    /// The task finished (or expired) and its live state is gone.
    #[error("task {0} is not live")]
    Gone(TaskId),
    /// The step was cancelled before it started.
    #[error("step {1} of task {0} was cancelled")]
    Canceled(TaskId, StepId),
}

impl TaskContext {
    /// The context of the task `spec`, with its plan.
    pub fn new(spec: &TaskSpec, plan: Option<Plan>) -> Self {
        Self {
            formats: spec.formats.clone(),
            selectors: spec.selectors.clone(),
            actions: spec.actions.clone(),
            url: spec.url.clone(),
            plan,
        }
    }

    /// The site the task was planned for, once the planner set its plan.
    pub fn site(&self) -> Option<&SiteKeys> {
        self.plan.as_ref().map(|plan| &plan.site)
    }

    /// Who makes each requested format in one step, as the planner decided it (`Step::work`).
    pub fn step_work(&self, step: StepId) -> Option<&Assignment> {
        self.plan.as_ref()?.step(step).map(|s| &s.work)
    }
}
