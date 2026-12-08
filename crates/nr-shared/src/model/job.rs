use serde::{Deserialize, Serialize};

use super::{Action, Country, ProxyRef, Route, SiteKeys, StepId, TaskId};

/// What a scraper's step delivers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivers {
    /// The page: once it is ready, the requested formats the scraper
    /// outputs are stored and, for the rest, the document its parses read
    /// (what was requested is read from the task, [`crate::producer`]).
    /// Only a task's step delivers a page.
    Page,
    /// The session it captured alone: without one, the step failed.
    /// Nothing is parsed or stored but the session's bundle.
    Session,
    /// The reply alone: its status and cookies, as judged. Nothing is
    /// parsed or stored.
    Reply,
}

/// How much a step's page loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Loads {
    /// What the page asks for, but video and audio (and images and fonts
    /// when no picture of it is wanted).
    Whole,
    /// The documents and what a check on them needs: every asset the
    /// browser tells apart before it is sent and a page's state does not
    /// depend on (images, media, fonts, prefetches) is left out.
    Least,
}

/// One unit of work for a scraper: the payload of an item in the step pool
/// of its kind (`pool::steps`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrapeJob {
    /// The task the step is of; for a background job, the job's own id.
    pub task_id: TaskId,
    /// The step's id in its task's plan (0 for a background job).
    pub step_id: StepId,
    /// What the step delivers.
    pub delivers: Delivers,
    /// How much its page loads.
    pub loads: Loads,
    /// The address to fetch.
    pub url: String,
    /// The site the address belongs to, as its plan named it.
    pub site: SiteKeys,
    /// The country the step is for (ISO 3166-1 alpha-2, upper case), its
    /// market: its task's ([`crate::model::TaskSpec::country`]); for a
    /// background job, the one its setter names. What an action program's
    /// `{country}` is, whatever country its exit is in.
    /// None only in the job of a browser's own measurement, which is no
    /// step of any task or unit and whose page nothing acts on.
    pub country: Option<Country>,
    /// The proxy the step goes out through; none: directly, with no seed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxyRef>,
    /// What the scraper is to the site on the step's route, with what it
    /// carries, as the one that set it chose ([`crate::model::Step::route`]):
    /// a new visitor, carrying a session, or on its warm state on the
    /// origin, which a scraper takes for no other.
    pub route: Route,
    /// Whether the step captures a session for the pool when it succeeds,
    /// as the one that set it decided ([`crate::model::Step::capture_session`];
    /// always, for a step that delivers [`Delivers::Session`]): the scraper
    /// reads it alone.
    pub capture_session: bool,
    /// How long the bundle of a session this step captures is kept in
    /// storage, when the one that set the step says; none, the scraper's
    /// own default (a task's step).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_keep_ms: Option<u64>,
    /// What the page does once it is ready: its task's actions, the site
    /// actions its plan gives ([`crate::model::Plan::site_actions`]), else
    /// its request's own ([`crate::model::TaskSpec::actions`]); none for a
    /// background step.
    #[serde(default)]
    pub actions: Vec<Action>,
    /// The site actions (their id) `actions` are; none: its request's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_actions: Option<String>,
    /// Whether a solver unit that asks an outside solving service may act
    /// on the step's page, as the one that set a background job says;
    /// false for every task's step.
    #[serde(default)]
    pub may_ask_outside: bool,
    /// Whether the step hands its parses the style sheets its page links to, as its plan says
    /// ([`crate::model::Step::sheets`]); false for a background step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sheets: bool,
    /// Absolute unix-ms deadline for this step.
    pub deadline_at_ms: u64,
    /// The bytes the step may send and receive through its exit: what its
    /// task had left of its limit of traffic when the scraper took it
    /// ([`crate::tasks::traffic_left`]); a background step, which has no
    /// task, the whole limit ([`crate::tasks::TRAFFIC_LIMIT_BYTES`]). The
    /// step stops once it spent that much, and does not start with nothing
    /// left.
    pub traffic_left_bytes: u64,
}
