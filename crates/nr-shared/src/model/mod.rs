//! Wire model: everything that crosses a service boundary.

mod action;
mod capability;
mod content;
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
mod storage;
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

pub use action::{Action, MAX_CAPTURE_NAME_CHARS, MAX_TEXT_LEN, TARGET_WAIT_MS, Verb};
pub use capability::{Feature, ScraperStatus, WarmKey};
pub use content::{ContentKind, NotMade};
pub use crawl::{
    ChildEnd, CrawlPage, CrawlSpec, MapSpec, Reach, SearchSpec, SitemapUse, TaskType, TaskTypeSpec,
};
pub use events::{EndedSession, EndedStep, TaskEnded};
pub use format::{Format, FormatSpec};
pub use job::{Delivers, Loads, ScrapeJob};
pub use kind::{EngineClass, ScraperKind};
pub use outcome::{
    Answer, Artifact, Blame, Failure, FailureReason, GivenUpStep, PageRequests, Refusal,
    StepRecord, StoredDocument, StoredSnapshot, Timings, WaitedOn,
};
pub use parse::{ParseRecord, ParseSpec};
pub use plan::{Plan, Route, RouteState, SessionRef, SiteActions, SiteKeys, Step};
pub use proxy::{
    ExitBinding, ExitPlace, GeoPoint, GroupKey, LOCAL_SEED_ID, ProxyKind, ProxyRef, ProxySeed,
    SESSION_PLACEHOLDER, is_valid_group, is_valid_seed_id,
};
pub use selector::{Query, Selector, Selectors};
pub use storage::{StoredBlob, StoredBundle};
pub use task::{
    CountryChoice, Ended, LiveState, TaskEnd, TaskResult, TaskSpec, TaskStatus, UrlPlace,
};
pub use verdict::{CheckId, Means, Verdict};

/// Id of a task: a UUID v7 the planner gives it when it makes the task.
pub type TaskId = uuid::Uuid;
/// Index of a step inside a plan.
pub type StepId = u16;
