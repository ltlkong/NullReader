use serde::{Deserialize, Serialize};

use super::{
    Ended, EngineClass, Failure, Plan, ProxyRef, RouteState, ScraperKind, SessionRef, StepId,
    StepRecord, TaskEnd, TaskId, TaskResult, TaskSpec,
};

/// Published on `keys::CH_TASK_ENDED` for every task once Postgres holds it finished and its live
/// data is wiped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskEnded {
    /// The task's id.
    pub task_id: TaskId,
    /// The URL the task fetched ([`TaskSpec::url`]).
    pub url: String,
    /// `scheme://host[:port]` of it: the site, as the session pool keeps its sessions.
    pub origin: String,
    /// The task's country ([`TaskSpec::country`]).
    pub country: String,
    /// When the task was accepted (unix ms, [`TaskSpec::created_at_ms`]).
    pub created_at_ms: u64,
    /// How it ended ([`TaskResult::status`]).
    pub status: Ended,
    /// From the task's creation until it ended ([`TaskResult::total_ms`]).
    pub total_ms: u64,
    /// The step that won the task, as task management recorded it, when the task succeeded
    /// ([`TaskEnded::winner`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winner: Option<StepId>,
    /// What each step that reported did, in the order of their ids.
    pub steps: Vec<EndedStep>,
    /// Why a failed task ended ([`TaskResult::Failed`]); none when it succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<TaskEnd>,
}

/// What a step of an ended task did: its report ([`StepRecord`]), with what its plan gave it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndedStep {
    /// The step's id in its task's plan.
    pub step_id: StepId,
    /// The scraper kind that ran it.
    #[serde(rename = "kind")]
    pub scraper: ScraperKind,
    /// The kind's class, as the planner chose the route (`Step::class`).
    pub class: EngineClass,
    /// When its scraper claimed it ([`StepRecord::claimed_at_ms`]).
    pub claimed_at_ms: u64,
    /// From its claim until it had the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_ms: Option<u64>,
    /// Succeeded with its page judged whole ([`StepRecord::whole`]).
    pub whole: bool,
    /// Why it did not succeed ([`StepRecord::failure`]); none when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// The session its route carried (`Step::route`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<EndedSession>,
    /// What it was to the site as it ran ([`StepRecord::state`]).
    pub state: RouteState,
    /// The kind that captured the session it captured ([`StepRecord::session_captured`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captured: Option<ScraperKind>,
}

/// A session a step carried, with where its exit comes out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndedSession {
    /// The session, as the step's route carried it.
    pub session: SessionRef,
    /// The country the step's exit comes out in ([`ProxyRef::country`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
}

impl TaskEnded {
    /// The task `spec` ended as `held` (what Postgres holds), after the steps of `plan` reported
    /// `attempts`, `winner` having won it.
    pub fn of(
        spec: &TaskSpec,
        plan: Option<&Plan>,
        attempts: &[StepRecord],
        winner: Option<StepId>,
        held: &TaskResult,
    ) -> Self {
        let mut steps: Vec<EndedStep> = attempts
            .iter()
            .filter_map(|a| {
                let step = plan?.step(a.step_id)?;
                let session = step.route.session().map(|session| EndedSession {
                    session: session.clone(),
                    country: step
                        .proxy
                        .as_ref()
                        .and_then(ProxyRef::country)
                        .map(str::to_string),
                });
                Some(EndedStep {
                    step_id: a.step_id,
                    scraper: a.scraper.clone(),
                    class: step.class,
                    claimed_at_ms: a.claimed_at_ms,
                    page_ms: a
                        .timings
                        .ttfb_ms
                        .zip(a.timings.hold_ms)
                        .map(|(to, held)| to + held),
                    whole: a.whole(),
                    failure: a.failure.clone(),
                    session,
                    state: a.state,
                    captured: a.session_captured.as_ref().map(|s| s.scraper.clone()),
                })
            })
            .collect();
        steps.sort_by_key(|s| s.step_id);
        Self {
            task_id: spec.id,
            url: spec.url.clone(),
            origin: spec.origin.clone(),
            country: spec.country.clone(),
            created_at_ms: spec.created_at_ms,
            status: held.status(),
            total_ms: held.total_ms(),
            winner: winner.filter(|_| held.status() == Ended::Success),
            steps,
            ended: held.failure().map(|(_, ended)| ended.clone()),
        }
    }

    /// The step that won the task, when it succeeded.
    pub fn winner(&self) -> Option<&EndedStep> {
        let id = self.winner?;
        self.steps.iter().find(|s| s.step_id == id)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model/events.rs"]
mod tests;
