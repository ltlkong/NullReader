use serde::{Deserialize, Serialize};

use super::{
    Action, Artifact, CrawlPage, Failure, Format, NotMade, ScraperKind, Selectors, TaskId,
    TaskTypeSpec,
};

/// Where a task stands, as a client sees it (the API's `status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    /// Accepted: no step or child of it is set yet.
    Todo,
    /// Not finished: its steps or children are set or worked on, it is set to end and its end is
    /// not in Postgres yet, or it was lost.
    Running,
    /// Finished, its end in Postgres: the artifacts are available.
    Success,
    /// Finished, its end in Postgres, without a result: `error` says why.
    Failed,
}

impl TaskStatus {
    /// The name as written (`todo`).
    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Todo => "todo",
            TaskStatus::Running => "running",
            TaskStatus::Success => "success",
            TaskStatus::Failed => "failed",
        }
    }

    /// Finished: `success` or `failed`.
    pub fn is_terminal(self) -> bool {
        matches!(self, TaskStatus::Success | TaskStatus::Failed)
    }
}

impl From<Ended> for TaskStatus {
    fn from(ended: Ended) -> Self {
        match ended {
            Ended::Success => TaskStatus::Success,
            Ended::Failed => TaskStatus::Failed,
        }
    }
}

/// Where a task stands in its live data (the task store, while it is there).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveState {
    /// Made: no step or child of it is set yet.
    Todo,
    /// Its steps or children are set.
    Running,
    /// Set to end: its result is held, and it is being written to Postgres.
    Ending,
}

impl LiveState {
    /// The name as the task store writes it (`todo`).
    pub fn as_str(self) -> &'static str {
        match self {
            LiveState::Todo => "todo",
            LiveState::Running => "running",
            LiveState::Ending => "ending",
        }
    }

    /// The state of a name as written; none for a name it is not.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "todo" => LiveState::Todo,
            "running" => LiveState::Running,
            "ending" => LiveState::Ending,
            _ => return None,
        })
    }
}

/// How a task ended: of its result ([`TaskResult::status`]), of a child as its parent reads it
/// ([`super::ChildEnd`]), and of a task ended ([`super::TaskEnded`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// It succeeded.
    Success,
    /// It failed.
    Failed,
}

impl Ended {
    /// The name as written (`success`), as a task's row holds it.
    pub fn as_str(self) -> &'static str {
        match self {
            Ended::Success => "success",
            Ended::Failed => "failed",
        }
    }
}

/// Why a task failed, each way a task fails.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum TaskEnd {
    /// Its deadline passed: with routes or parses still pending, what they were.
    Deadline,
    /// The site refused this kind, the highest on the ladder serving the request, through every
    /// exit it may go out through.
    Refused {
        /// The kind its last refused routes ran on.
        #[cfg_attr(feature = "openapi", schema(value_type = String))]
        #[serde(rename = "kind")]
        scraper: ScraperKind,
    },
    /// No route was left: no kind running serves it, no exit could carry any, or every route it may
    /// take ended.
    NoRoute,
    /// Every route left was expected to take longer than the task had left.
    OutOfTime,
    /// Its traffic was spent.
    Traffic,
    /// It lost its scraper twice.
    Lost,
    /// The site's server errors were its own reply.
    OwnAnswer,
    /// A parse of its winning step failed.
    Parse,
    /// The request's own end: the page or host it names does not exist, its action does not fit the
    /// page, no format it asks can be made of what came, robots.txt disallows it.
    Request,
    /// The page or an output was larger than a limit this deployment configured.
    TooLarge,
    /// A crawl or a map closed with nothing to deliver.
    Closed,
    /// A follower whose leader was lost before it ended it.
    LeaderLost,
    /// The planner could not plan it.
    Unplanned,
    /// Its end could not be written to Postgres as it was decided.
    Unrecorded,
}

/// The normalized, validated task as it travels through the pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSpec {
    /// The task's id.
    pub id: TaskId,
    /// What the task is: a scrape, or a crawl or a map with its own request's fields.
    #[serde(rename = "kind")]
    pub type_spec: TaskTypeSpec,
    /// The crawl or the map the task is a page of (a child, always a scrape).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<TaskId>,
    /// Normalized URL; this is what gets fetched.
    pub url: String,
    /// The URL as the request sent it.
    pub original_url: String,
    /// `scheme://host[:port]`.
    pub origin: String,
    /// The formats asked for, the default ones when the request named none.
    pub formats: Vec<Format>,
    /// The country the task runs in, its preferred exit market.
    pub country: String,
    /// How the planner chose its country; its plan's notes say it ([`CountryChoice::note`]).
    pub country_chosen: CountryChoice,
    /// What the page does once it is ready: the request's own actions.
    #[serde(default)]
    pub actions: Vec<Action>,
    /// The values the request reads off its page, by name: its selectors, as given.
    #[serde(default, skip_serializing_if = "Selectors::is_empty")]
    pub selectors: Selectors,
    /// Absolute unix-ms deadline for the whole task: the task is finished then at the latest.
    pub deadline_at_ms: u64,
    /// The bytes the task's steps may send and receive through the exits, all together
    /// ([`crate::tasks::traffic_left`]).
    pub traffic_limit_bytes: u64,
    /// When the planner made the task (unix ms).
    pub created_at_ms: u64,
    /// The planner instance holding the request (a sync request).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
}

/// How the planner chose a task's country, once, when it made the task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum CountryChoice {
    /// Its request named it: kept as named, whether an exit serves it or not.
    Named,
    /// Its request named none, and its URL shows it.
    Url {
        /// Where the URL shows it.
        place: UrlPlace,
        /// What is written there (`uk`, `en-ca`).
        written: String,
    },
    /// Its request named none, and its URL shows no country whose market an exit serves.
    Default,
}

/// Where a URL shows a country.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UrlPlace {
    /// Its country-code top-level domain: the last label of its public suffix (`uk` of `co.uk`).
    TopLevelDomain,
    /// A label before its registrable domain.
    Subdomain,
    /// Its path's first segment.
    Path,
}

impl UrlPlace {
    /// The place in words (`top-level domain`).
    pub fn as_str(self) -> &'static str {
        match self {
            UrlPlace::TopLevelDomain => "top-level domain",
            UrlPlace::Subdomain => "subdomain",
            UrlPlace::Path => "path",
        }
    }
}

impl CountryChoice {
    /// What a task's plan says of its country `country` chosen so ([`crate::model::Plan::notes`]).
    pub fn note(&self, country: &str) -> String {
        match self {
            CountryChoice::Named => format!("the country {country}: the request named it"),
            CountryChoice::Url { place, written } => format!(
                "the country {country}: the request named none, and the URL's {} `{written}` \
                 names it, a market an exit serves",
                place.as_str()
            ),
            CountryChoice::Default => format!(
                "the country {country}: the request named none, and the URL shows no country \
                 whose market an exit serves: the deployment's default"
            ),
        }
    }
}

/// Final state of a task: what Postgres holds once it is finished, and what its caller is answered
/// with.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TaskResult {
    /// It succeeded.
    Success {
        /// The task's id.
        task_id: TaskId,
        /// From the task's creation until it ended.
        total_ms: u64,
        /// Its outputs, one per requested format made (a map's, its one list, `map`).
        #[serde(default)]
        artifacts: Vec<Artifact>,
        /// The scraper kind of the step that produced the artifacts; none for a crawl or a map.
        #[serde(rename = "kind", default, skip_serializing_if = "Option::is_none")]
        scraper: Option<ScraperKind>,
        /// A finished crawl's pages, in the order they ended.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pages: Vec<CrawlPage>,
        /// The formats asked for that its page could not be made into, each with why.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        not_made: Vec<NotMade>,
    },
    /// It failed.
    Failed {
        /// The task's id.
        task_id: TaskId,
        /// From the task's creation until it ended.
        total_ms: u64,
        /// What happened: the failure the task ended with.
        cause: Failure,
        /// Why the task ended with it.
        ended: TaskEnd,
    },
}

impl TaskResult {
    /// The task's id.
    pub fn task_id(&self) -> TaskId {
        match self {
            TaskResult::Success { task_id, .. } | TaskResult::Failed { task_id, .. } => *task_id,
        }
    }

    /// From the task's creation until it ended.
    pub fn total_ms(&self) -> u64 {
        match self {
            TaskResult::Success { total_ms, .. } | TaskResult::Failed { total_ms, .. } => *total_ms,
        }
    }

    /// How it ended.
    pub fn status(&self) -> Ended {
        match self {
            TaskResult::Success { .. } => Ended::Success,
            TaskResult::Failed { .. } => Ended::Failed,
        }
    }

    /// Its outputs; empty unless it succeeded.
    pub fn artifacts(&self) -> &[Artifact] {
        match self {
            TaskResult::Success { artifacts, .. } => artifacts,
            TaskResult::Failed { .. } => &[],
        }
    }

    /// The scraper kind of the step that produced its artifacts.
    pub fn scraper(&self) -> Option<&ScraperKind> {
        match self {
            TaskResult::Success { scraper, .. } => scraper.as_ref(),
            TaskResult::Failed { .. } => None,
        }
    }

    /// Why it failed, and why it ended so; none when it succeeded.
    pub fn failure(&self) -> Option<(&Failure, &TaskEnd)> {
        match self {
            TaskResult::Success { .. } => None,
            TaskResult::Failed { cause, ended, .. } => Some((cause, ended)),
        }
    }
}
