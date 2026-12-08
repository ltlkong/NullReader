//! The public HTTP API's model, shared by the services that serve it (gateway, planner, worker) and
//! the API clients that call it.

mod batch;
mod capabilities;
pub mod client;
mod crawl;
mod detail;
mod error;
mod page;
mod parse;
pub mod paths;
#[cfg(feature = "server")]
mod refused;
mod request;
mod search;
mod task;

pub use batch::{BATCH_URLS_MOST, BatchScrapeRequest};
pub use capabilities::{CapabilitiesView, LimitsView, ParserView, ScraperView};
pub use crawl::{
    CRAWL_DEPTH_DEFAULT, CRAWL_LIMIT_DEFAULT, CRAWL_LIMIT_MOST, CrawlRequest, MAP_LIMIT_DEFAULT,
    MAP_LIMIT_MOST, MapRequest, PATTERN_MOST_CHARS, PATTERNS_MOST, SEARCH_MOST_CHARS,
};
pub use detail::{
    ExitView, GivenUpStepView, Outcome, ParserCallView, PendingState, PendingStepView, PlanView,
    PlannedStepView, ProducedArtifact, ProducerKind, ProducerView, RequestView, Source,
    StepExitView, StepView, TaskDetail, TimingsView, VerdictView,
};
pub use error::{ErrorBody, ErrorDetail};
pub use page::{PAGE_LIMIT_DEFAULT, PAGE_LIMIT_MOST, Page, PageQuery};
pub use parse::{FILE_PART, FORMATS_PART, ParseForm, SYNC_PART, TIMEOUT_MS_PART, UploadedFile};
#[cfg(feature = "server")]
pub use refused::Refused;
pub use request::ScrapeRequest;
pub use search::{QUERY_MOST_CHARS, SEARCH_LIMIT_DEFAULT, SEARCH_LIMIT_MOST, SearchRequest};
pub use task::{ArtifactView, FailureView, PageView, TaskSummary, TaskView};

/// The longest time a deployment may give a type of task (`planner.deadline_ms`).
pub const LONGEST_DEADLINE_MS: u64 = 3_600_000;
/// How long the planner holds a sync request past its task's deadline.
pub const SYNC_GRACE_MS: u64 = 2_000;
/// The longest a sync request is held: what the gateway's time for a forwarded request outlasts.
pub const LONGEST_WAIT_MS: u64 = LONGEST_DEADLINE_MS + SYNC_GRACE_MS;
/// The largest body of a request (but a seed set's upload, which has its own, [`SET_LIMIT_BYTES`]).
pub const BODY_LIMIT_BYTES: usize = 256 * 1024;
/// The largest body of a seed set's upload.
pub const SET_LIMIT_BYTES: usize = 4 * 1024 * 1024;
/// The largest body of a file's upload to be parsed (`POST /v1/parse`), the whole form: a task's
/// traffic, which a parse task spends on its file alone.
pub const UPLOAD_LIMIT_BYTES: usize = 64 * 1024 * 1024;

#[cfg(test)]
#[path = "../../tests/unit/api/mod.rs"]
mod tests;
