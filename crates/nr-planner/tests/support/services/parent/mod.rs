//! What the tests of every parent's module and the intake's share.

use std::collections::BTreeMap;

use nr_shared::model::{
    Artifact, ChildEnd, CountryChoice, Ended, Failure, FailureReason, Format, LiveState, TaskId,
    TaskSpec, TaskTypeSpec,
};
use nr_shared::tasks::TaskSnapshot;

use crate::services::parent::traffic_limit;

/// The format a crawl's request asks of its pages in these tests.
pub(crate) const TEXT: Format = Format::from_static("page-text");

/// When the parents of these tests are made.
pub(crate) const T0: u64 = 1_000_000;

/// How long the parents of these tests have.
pub(crate) const BUDGET: u64 = 600_000;

/// The time a scrape is given in these tests, which each child is given from when it is made.
pub(crate) const SCRAPE_MS: u64 = 30_000;

/// The parent of `kind` starting at `url`, made at [`T0`] with [`BUDGET`].
pub(crate) fn parent(id: TaskId, url: &str, kind: TaskTypeSpec) -> TaskSpec {
    let formats = match kind {
        TaskTypeSpec::Crawl(_) => vec![TEXT],
        TaskTypeSpec::Map(_) | TaskTypeSpec::Scrape | TaskTypeSpec::Search(_) => Vec::new(),
    };
    let origin = url::Url::parse(url).unwrap().origin().ascii_serialization();
    TaskSpec {
        id,
        traffic_limit_bytes: traffic_limit(&kind),
        type_spec: kind,
        parent: None,
        url: url.to_owned(),
        original_url: url.to_owned(),
        origin,
        formats,
        country: "US".to_owned(),
        country_chosen: CountryChoice::Default,
        actions: Vec::new(),
        selectors: BTreeMap::new(),
        deadline_at_ms: T0 + BUDGET,
        created_at_ms: T0,
        reply_to: None,
    }
}

/// Parent `spec` as a planner's first pick reads it: made, never turned.
pub(crate) fn snapshot(spec: TaskSpec) -> TaskSnapshot {
    TaskSnapshot {
        leader: None,
        replied: None,
        followers: Vec::new(),
        spec,
        status: Some(LiveState::Todo),
        plan: None,
        planned: 0,
        ends: 0,
        result: None,
        attempts: Vec::new(),
        given_up: Vec::new(),
        late: None,
        winner: None,
        parses: Vec::new(),
        deadline_passed: false,
        traffic_bytes: 0,
        child_ends: Vec::new(),
        parent_state: None,
    }
}

/// The key a child `task` stores its artifact of `format` under in these tests.
pub(crate) fn key_of(task: TaskId, format: &Format) -> String {
    format!("a/test/{task}/{format}")
}

/// An artifact of `format` child `task` stored.
pub(crate) fn artifact(task: TaskId, format: &Format) -> Artifact {
    Artifact {
        format: format.clone(),
        storage_key: key_of(task, format),
        size: 1,
        content_type: "application/json".to_owned(),
    }
}

/// Child `task`, asked at `url`, collected.
pub(crate) fn collected(
    task: TaskId,
    url: &str,
    replied: Option<&str>,
    formats: &[Format],
) -> ChildEnd {
    ChildEnd {
        task_id: task,
        url: url.to_owned(),
        replied_url: Some(replied.unwrap_or(url).to_owned()),
        status: Ended::Success,
        artifacts: formats
            .iter()
            .map(|format| artifact(task, format))
            .collect(),
        error: None,
        traffic_bytes: 1_000,
    }
}

/// Child `task`, asked at `url`, failed: `why`, the site's.
pub(crate) fn failed(task: TaskId, url: &str, why: &str) -> ChildEnd {
    ChildEnd {
        task_id: task,
        url: url.to_owned(),
        replied_url: None,
        status: Ended::Failed,
        artifacts: Vec::new(),
        error: Some(Failure::new(FailureReason::HttpStatus, why)),
        traffic_bytes: 1_000,
    }
}
