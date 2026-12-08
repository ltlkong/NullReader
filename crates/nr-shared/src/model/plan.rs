use serde::{Deserialize, Serialize};

use super::{Action, EngineClass, ProxyRef, ScraperKind, StepId, TaskId};
use crate::producer::Assignment;

/// Identity of the site a URL belongs to, at two granularities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteKeys {
    /// `scheme://host[:port]` of the URL.
    pub origin: String,
    /// The page template the URL was matched to, when one is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
}

/// A reusable session bundle (cookies, storage) as a step carries it or a scraper reports it
/// captured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRef {
    /// The key the bundle is stored under.
    pub storage_key: String,
    /// The scraper kind that captured the session: the browser whose identity the bundle names.
    #[serde(rename = "kind")]
    pub scraper: ScraperKind,
    /// When the session was captured (unix ms).
    pub created_at_ms: u64,
    /// When the stored bundle expires (unix ms), as the worker that stored it said.
    pub expires_at_ms: u64,
    /// The session got a whole page before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub proven: bool,
}

impl SessionRef {
    /// How old the session is at `at_ms` (unix ms): from when it was captured.
    pub fn age_at(&self, at_ms: u64) -> u64 {
        at_ms.saturating_sub(self.created_at_ms)
    }
}

/// What a scraper is to the site on a route.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    strum::IntoStaticStr,
    strum::EnumString,
    strum::VariantArray,
)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum RouteState {
    /// A new visitor: no session, a fresh page.
    #[default]
    New,
    /// Carrying a session of the site from the pool.
    Session,
    /// On the kind's warm state on the origin.
    Warm,
    /// Served from the page an earlier task's step stored: no scraper runs it, the planner ends it
    /// ([`Route::Cached`]).
    Cached,
}

/// What a step is to the site on its route, with what it carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Route {
    /// A new visitor: no session, a fresh page.
    New,
    /// Carrying this session of the site from the pool.
    Session(SessionRef),
    /// On the warm state the scraper instance `instance` holds on the origin, through the step's
    /// exit.
    Warm {
        /// The instance (its registry id) that holds the warm state.
        instance: String,
    },
    /// Served from the page step `step` of an earlier task fetched and stored: the planner runs it,
    /// through no pool.
    Cached {
        /// The step whose stored page it takes.
        step: ServedFrom,
    },
}

/// The step of an earlier task whose stored page a task was served from, and when that step fetched
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ServedFrom {
    /// The earlier task.
    #[cfg_attr(feature = "openapi", schema(value_type = uuid::Uuid))]
    pub task_id: TaskId,
    /// Its step that fetched the page.
    pub step_id: StepId,
    /// When that step fetched it: when its scraper claimed it (unix ms).
    pub fetched_at_ms: u64,
}

impl Route {
    /// Its state, without what it carries.
    pub fn state(&self) -> RouteState {
        match self {
            Route::New => RouteState::New,
            Route::Session(_) => RouteState::Session,
            Route::Warm { .. } => RouteState::Warm,
            Route::Cached { .. } => RouteState::Cached,
        }
    }

    /// The session it carries.
    pub fn session(&self) -> Option<&SessionRef> {
        match self {
            Route::Session(session) => Some(session),
            Route::New | Route::Warm { .. } | Route::Cached { .. } => None,
        }
    }
}

/// One route of a task, set in the pool of its scraper kind.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    /// The step's id in the plan.
    pub id: StepId,
    /// The scraper kind whose step pool the step is set in.
    #[serde(rename = "kind")]
    pub scraper: ScraperKind,
    /// The kind's class, as the planner chose the route.
    pub class: EngineClass,
    /// The proxy the step goes out through; none: directly, with no seed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxyRef>,
    /// What the scraper is to the site on the route, with what it carries.
    pub route: Route,
    /// The step captures a session for the pool when it succeeds, as the planner decided.
    pub capture_session: bool,
    /// The time the step is given from when it is set in its pool (never past the task's own
    /// deadline).
    pub timeout_ms: u64,
    /// The step is late when its document has not come whole and been parsed this long after its
    /// scraper took it (owner, 2026-12-08; `Timings::document_ms`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late_after_ms: Option<u64>,
    /// The step is late at its exit when its way through its exit is not open this long after it
    /// was first asked (owner, 2026-12-08). None directly, nor through an exit whose time to open a
    /// way is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_late_after_ms: Option<u64>,
    /// When the planner's write set the step in its pool (unix ms; set by that write,
    /// [`crate::tasks::Tasks::planned`]).
    #[serde(default)]
    pub offered_at_ms: u64,
    /// Who makes each requested format on this step: the scraper itself, or a parser it hands a
    /// file to.
    pub work: Assignment,
    /// The step hands its parses the style sheets its page links to: a format asked is made by a
    /// producer that declares it reads how the page looks ([`crate::model::FormatSpec::looks`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sheets: bool,
}

/// The routes the planner set in the pools for a task so far, in the order it set them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    /// The site the task was planned for.
    pub site: SiteKeys,
    /// The routes set so far, in the order they were set.
    pub steps: Vec<Step>,
    /// The steps that ended whose end the planner has weighed: those it heard when it last wrote
    /// the plan.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heard: Vec<StepId>,
    /// The step whose scraper told it late that the planner weighed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late: Option<StepId>,
    /// When the task was first planned (unix ms).
    #[serde(default)]
    pub planned_at_ms: u64,
    /// Why the planner set each step, and what it left out of the plan and why, said for whoever
    /// reads the task (its detail shows them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The site actions the task runs, given when it was first planned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_actions: Option<SiteActions>,
}

/// Site actions as a task runs them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SiteActions {
    /// Their id in the seed: a step that does not fit the page says it.
    pub id: String,
    /// The actions, in the order they run.
    pub steps: Vec<Action>,
}

impl Plan {
    /// The step of id `id`, when the plan holds it.
    pub fn step(&self, id: StepId) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }

    /// The plan as kept in Postgres.
    #[must_use]
    pub fn without_proxy_urls(&self) -> Plan {
        let mut plan = self.clone();
        for step in &mut plan.steps {
            if let Some(proxy) = &mut step.proxy {
                proxy.url = None;
            }
        }
        plan
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model/plan.rs"]
mod tests;
