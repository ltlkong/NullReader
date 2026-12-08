//! Wire model: everything that crosses a service boundary.

mod action;
mod capability;
mod content;
mod country;
mod crawl;
mod events;
mod format;
mod job;
mod kind;
pub(crate) mod name;
mod outcome;
mod parse;
mod plan;
mod proxy;
mod selector;
mod task;
mod verdict;

/// Made-up formats for tests.
#[cfg(test)]
#[path = "../../tests/support/model/format.rs"]
pub(crate) mod made_up_formats;
/// Made-up kinds for tests.
#[cfg(test)]
#[path = "../../tests/support/model/kind.rs"]
pub(crate) mod made_up_kinds;

pub use action::{
    Action, MAX_CAPTURE_NAME_CHARS, MAX_LOOP_TIMES, MAX_TEXT_LEN, Seeded, TARGET_WAIT_MS, Verb,
    WrittenCapture,
};
pub use capability::{Feature, ScraperStatus, WarmId, WarmKey};
pub use content::{ContentKind, NotMade};
pub use country::{Country, NoCountry};
pub use crawl::{
    BatchPage, BatchSpec, BatchUrl, ChildEnd, CrawlPage, CrawlSpec, MapSpec, Reach, SearchSpec,
    SitemapUse, TaskType, TaskTypeSpec, UploadSpec,
};
pub use events::{EndedSession, EndedStep, TaskEnded};
pub use format::{Format, FormatSpec};
pub use job::{Delivers, Loads, ScrapeJob};
pub use kind::{EngineClass, ScraperKind};
pub use outcome::{
    Answer, Artifact, Blame, Failure, FailureReason, GivenUpStep, LoopRun, PageRequests, Refusal,
    StepRecord, StoredDocument, StoredSheet, StoredSnapshot, Timings, WaitedOn,
};
pub use parse::{ParseRecord, ParseSpec};
pub use plan::{Plan, Route, RouteState, ServedFrom, SessionRef, SiteActions, SiteKeys, Step};
pub use proxy::{
    ExitPlace, GeoPoint, GroupKey, LOCAL_SEED_ID, ProxyKind, ProxyRef, ProxySeed,
    SESSION_PLACEHOLDER, SiteToken, is_valid_group, is_valid_seed_id,
};
pub use selector::{Query, Selector, Selectors};
pub use task::{
    CountryChoice, Ended, LiveState, TaskEnd, TaskResult, TaskSpec, TaskStatus, UrlPlace,
};
pub use verdict::{CheckId, Means, Verdict};

/// Id of a task: a UUID v7 the planner gives it when it makes the task.
pub type TaskId = uuid::Uuid;
/// Index of a step inside a plan.
pub type StepId = u16;
