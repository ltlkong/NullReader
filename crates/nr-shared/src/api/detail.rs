//! A task's detail, as `GET /v1/tasks/{id}/detail` answers it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{FailureView, PageView, TaskView};
use crate::model::{
    CheckId, Country, EngineClass, ExitPlace, Format, LoopRun, Means, NotMade, PageRequests,
    ProxyKind, RouteState, ScraperKind, Selector, ServedFrom, StepId, TaskEnd, TaskId, TaskStatus,
    TaskTypeSpec,
};

/// Everything known about a task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TaskDetail {
    /// The task's id.
    #[cfg_attr(feature = "openapi", schema(value_type = uuid::Uuid))]
    pub task_id: TaskId,
    /// Where the task stands: `todo`, `running`, `success` or `failed`.
    pub status: TaskStatus,
    /// Where this answer was read from.
    pub source: Source,
    /// When the task was accepted.
    pub created_at_ms: u64,
    /// When the finished task was recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
    /// From acceptance until the task's result was decided (the winning step's success, or the
    /// failure).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_ms: Option<u64>,
    /// The request as it was accepted.
    pub request: RequestView,
    /// How the task was to be fetched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanView>,
    /// Every step that ran and reported, by step id.
    pub steps: Vec<StepView>,
    /// Every step given up without an outcome, by step id.
    pub given_up: Vec<GivenUpStepView>,
    /// Steps offered to the scrapers that have not reported yet.
    pub in_progress: Vec<PendingStepView>,
    /// The scraper kind of the step that won the task, for a finished success, as
    /// [`TaskView::scraper`].
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub scraper: Option<ScraperKind>,
    /// The task's results, one per requested format, with the producer that stored each.
    pub artifacts: Vec<ProducedArtifact>,
    /// A finished crawl's pages, in the order they ended, each with its artifacts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<PageView>,
    /// The formats asked for that the page could not be made into, each with why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_made: Vec<NotMade>,
    /// When its page came from the cache, as [`TaskView::served_from`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served_from: Option<ServedFrom>,
    /// Why the task failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<FailureView>,
    /// How the task came to end failed, as [`TaskView::ended`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<TaskEnd>,
    /// A finished batch's pages, as [`TaskView::results`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<TaskView>,
}

/// The request as accepted: after the URL was normalized and the default formats applied.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RequestView {
    /// What the task is: `scrape`, or a crawl or a map with its own fields as accepted.
    #[serde(rename = "kind")]
    pub type_spec: TaskTypeSpec,
    /// The crawl or the map the task is a page of.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<uuid::Uuid>))]
    pub parent: Option<TaskId>,
    /// The URL fetched (normalized); none for a parse, which has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The URL as sent; none for a parse.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_url: Option<String>,
    /// The formats asked for.
    pub formats: Vec<Format>,
    /// The country the task runs in, its preferred exit market (ISO country code).
    pub country: Country,
    /// The browser actions, described (typed text is left out).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
    /// The values the request reads off its page, by name, as given.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub selectors: BTreeMap<String, Selector>,
    /// Whether the caller waited for the task's result.
    pub sync: bool,
}

/// The task's plan: the site it was planned for and the routes set for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlanView {
    /// When the planner first planned the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planned_at_ms: Option<u64>,
    /// The site the task was planned for: its origin, and the page template it was matched to, if
    /// any.
    pub origin: String,
    /// The page template the task's address was matched to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// The routes the planner set in the pools, in the order it set them.
    pub steps: Vec<PlannedStepView>,
    /// What the planner left out of the plan and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// One planned step: the route the planner chose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlannedStepView {
    /// The step's id in the plan.
    pub step_id: StepId,
    /// The scraper kind to run it.
    #[serde(rename = "kind")]
    pub scraper: ScraperKind,
    /// The kind's class, as it declared it when the step was planned.
    pub class: EngineClass,
    /// The proxy seed to go out through.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ExitView>,
    /// The state it was to run in.
    pub route: RouteState,
    /// Whether the step was to save a session for later tasks if it succeeded, as the planner
    /// decided.
    pub capture_session: bool,
    /// When the planner set the step in its pool, offered to the scrapers.
    pub offered_at_ms: u64,
    /// The time the step was given, from when it was offered (never past the task's own deadline).
    pub timeout_ms: u64,
}

/// A proxy seed as the plan recorded it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ExitView {
    /// The seed's id (`local` is this service's own address).
    pub seed: String,
    /// How the seed yields its exits: `local`, `isp` or `rotating`.
    pub kind: ProxyKind,
    /// The group of seeds it is counted with on a site, as the operator set it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The exit market the operator set for the seed (ISO country code).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub market: Option<Country>,
    /// Where the seed's last health check came out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<ExitPlace>,
    /// The IP address the seed's last health check exited from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_ip: Option<String>,
}

/// A step that ran, as its scraper reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StepView {
    /// The step's id in the plan.
    pub step_id: StepId,
    /// The scraper kind that ran it.
    #[serde(rename = "kind")]
    pub scraper: ScraperKind,
    /// The scraper instance that ran it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// `succeeded`, `failed` or `canceled` (lost the race, or the task was over).
    pub outcome: Outcome,
    /// When the scraper claimed the step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claimed_at_ms: Option<u64>,
    /// When the scraper had its outcome: `claimed_at_ms` plus `timings.total_ms`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
    /// How long each phase of the step took.
    pub timings: TimingsView,
    /// The proxy seed it went out through.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy: Option<StepExitView>,
    /// The state it ran in: a new visitor, carrying one of the site's pooled browser sessions, or
    /// on a warm page.
    pub route: RouteState,
    /// Whether it saved a fresh session for later tasks.
    pub session_captured: bool,
    /// Why the session it was to capture was not captured (a step for the page delivers it all the
    /// same).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture_failure: Option<FailureView>,
    /// Who a light step presented itself as.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// The page's URL after redirects.
    pub url: String,
    /// The HTTP status of the page's reply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    /// Bytes of the page read.
    pub bytes: u64,
    /// What became of the requests of the page the scraper ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requests: Option<PageRequests>,
    /// How each `loop` of its actions went: the turns it ran whole, and why it ended before its
    /// `times` when it did.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loops: Vec<LoopRun>,
    /// What the detection rules made of the page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<VerdictView>,
    /// Why the step did not succeed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<FailureView>,
    /// What its scraper noted of it: a style sheet of its page left out, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// When it was served from the cache: the earlier task and step whose stored page it took,
    /// and when that step fetched it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served_from: Option<ServedFrom>,
    /// The parses of the document it stored, for the formats the scraper does not make itself.
    pub parsers: Vec<ParserCallView>,
}

/// How long each phase of a step took.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TimingsView {
    /// From the step being set in its pool until a scraper claimed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_wait_ms: Option<u64>,
    /// From the fetch starting until the document's reply came.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ttfb_ms: Option<u64>,
    /// From the reply until the page was judged by the detection rules and let through to the
    /// outputs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold_ms: Option<u64>,
    /// Light steps only: the renderer's time on a page that needed its JavaScript run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render_ms: Option<u64>,
    /// A page the scraper ran: from the fetch starting until its main frame committed the document
    /// it ended on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_ms: Option<u64>,
    /// Until that document was parsed (its DOMContentLoaded).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dom_content_loaded_ms: Option<u64>,
    /// From the scraper claiming the step until its document came whole and was parsed: its
    /// page's first DOMContentLoaded, or the end of the body of a reply taken as it was sent. What
    /// the step is late by and its time to its document learned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_ms: Option<u64>,
    /// Until the page's last document was first ready: at rest by the rules of a live page, or its
    /// time to become ready up; what was done on it after (actions, the walk) is not in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready_ms: Option<u64>,
    /// The rule of a live page that held its readiness last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready_held_by: Option<String>,
    /// From the fetch starting until the whole page was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetch_ms: Option<u64>,
    /// From the page being let through until the last output the scraper stores itself was stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_ms: Option<u64>,
    /// From the scraper claiming the step until it had its outcome.
    pub total_ms: u64,
}

/// The step's proxy seed, as in the plan, with what the step itself knew.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StepExitView {
    /// The seed, as the plan recorded it.
    #[serde(flatten)]
    pub seed: ExitView,
    /// The step went out through one of a `rotating` seed's tokens on the site: an address the
    /// site sees from the seed for as long as that token lives.
    pub sticky_session: bool,
}

/// What the detection rules judged a page to be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct VerdictView {
    /// `whole` when no rule held; otherwise what the deciding rule says the page is.
    #[serde(with = "page")]
    #[cfg_attr(feature = "openapi", schema(value_type = String, example = "whole"))]
    pub page: Option<Means>,
    /// The deciding rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// The vendor the page came through, when a rule named one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    /// A challenge's kind of check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckId>,
}

impl VerdictView {
    /// The page by the name the API writes: `whole` when no rule held.
    pub fn page_name(&self) -> &'static str {
        self.page.map_or(page::WHOLE, Means::as_str)
    }
}

/// A parse of a step's stored document, for formats the scraper does not make itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ParserCallView {
    /// The parser type, as it registered.
    pub parser: String,
    /// The parser instance that ran it.
    pub instance: String,
    /// The formats it made.
    pub formats: Vec<Format>,
    /// From its parser's claim until its last output was stored.
    pub duration_ms: u64,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<FailureView>,
}

/// A step given up without an outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GivenUpStepView {
    /// The step's id in the plan.
    pub step_id: StepId,
    /// The scraper kind the plan named for it.
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub scraper: Option<ScraperKind>,
    /// Why it was given up.
    pub failure: FailureView,
}

/// A step offered to the scrapers that has not reported yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PendingStepView {
    /// The step's id in the plan.
    pub step_id: StepId,
    /// The scraper kind the step was offered to.
    #[serde(rename = "kind")]
    pub scraper: ScraperKind,
    /// `waiting`: in its pool, no scraper has claimed it yet.
    pub state: PendingState,
    /// Why its state is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A result of the task and who stored it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProducedArtifact {
    /// The format it is.
    pub format: Format,
    /// Key to fetch the content with `GET /v1/blobs/{storage_key}`.
    pub storage_key: String,
    /// Size of the content in bytes.
    pub size: u64,
    /// Media type of the content.
    pub content_type: String,
    /// Who stored it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub producer: Option<ProducerView>,
}

/// Who stored an artifact: the scraper or parser, and the step it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProducerView {
    /// `scraper` or `parser`.
    pub kind: ProducerKind,
    /// The scraper kind or the parser type.
    pub name: String,
    /// The scraper or parser instance that stored it, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// The step that made it.
    pub step_id: StepId,
}

/// Where a detail was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::IntoStaticStr)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Source {
    /// The task's live data in Valkey.
    Live,
    /// The task's row in Postgres.
    Stored,
}

impl Source {
    /// The source by the name the API writes.
    pub fn as_str(self) -> &'static str {
        self.into()
    }
}

/// How a step's try ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::IntoStaticStr)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Outcome {
    /// It delivered the page.
    Succeeded,
    /// It did not deliver the page; its `failure` says why.
    Failed,
    /// It lost the race, or the task was over.
    Canceled,
}

impl Outcome {
    /// The outcome by the name the API writes.
    pub fn as_str(self) -> &'static str {
        self.into()
    }
}

/// Where a step offered to the scrapers stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::IntoStaticStr)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum PendingState {
    /// In its pool: no scraper has claimed it yet.
    Waiting,
    /// A scraper is running it (the pool does not record which).
    Claimed,
    /// No longer in the pool, its outcome not recorded yet.
    Reporting,
    /// Its pool could not be read.
    Unknown,
}

impl PendingState {
    /// The state by the name the API writes.
    pub fn as_str(self) -> &'static str {
        self.into()
    }
}

/// Who stored an artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::IntoStaticStr)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ProducerKind {
    /// The scraper stored what it fetched or captured.
    Scraper,
    /// A parser made the format from the scraper's page.
    Parser,
}

impl ProducerKind {
    /// The producer's kind by the name the API writes.
    pub fn as_str(self) -> &'static str {
        self.into()
    }
}

/// A verdict's page: what the deciding rule says the page is, written by its name.
mod page {
    use serde::de::IntoDeserializer;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use crate::model::Means;

    pub(super) const WHOLE: &str = "whole";

    #[expect(
        clippy::ref_option,
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's `serialize_with` passes the field by reference"
    )]
    pub(super) fn serialize<S: Serializer>(page: &Option<Means>, s: S) -> Result<S::Ok, S::Error> {
        match page {
            Some(means) => means.serialize(s),
            None => s.serialize_str(WHOLE),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Means>, D::Error> {
        let name = String::deserialize(d)?;
        if name == WHOLE {
            return Ok(None);
        }
        Means::deserialize(name.into_deserializer()).map(Some)
    }
}
