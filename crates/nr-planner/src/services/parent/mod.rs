//! What every parent (crawl, map, search) shares.

/// A parent's request and its children's ends, for the tests of every parent's module and the
/// intake's.
#[cfg(test)]
#[path = "../../../tests/support/services/parent/mod.rs"]
pub(crate) mod sample;

use nr_shared::model::{
    Failure, FailureReason, Format, Plan, Selectors, SiteKeys, TaskId, TaskResult, TaskSpec,
    TaskTypeSpec,
};
use nr_shared::tasks::{TRAFFIC_LIMIT_BYTES, TaskSnapshot, traffic_left};
use url::Url;

use crate::services::search;
use crate::services::sitemaps::MOST_FILES;

/// The bytes a task of `kind` may send and receive through the exits.
pub(crate) fn traffic_limit(kind: &TaskTypeSpec) -> u64 {
    let pages = match kind {
        TaskTypeSpec::Scrape => 1,
        TaskTypeSpec::Crawl(request) => u64::from(request.limit),
        TaskTypeSpec::Map(_) => 1 + MOST_FILES as u64,
        TaskTypeSpec::Search(request) => u64::from(search::most_pages(request)),
    };
    pages * TRAFFIC_LIMIT_BYTES
}

/// What a parent's turn comes to.
#[derive(Debug)]
pub(crate) enum Turned {
    /// It goes on: its plan and state to keep, the children it makes, in the order asked, and, for
    /// a crawl its robots.txt paces that holds a child back, when the next is due (unix ms).
    Write {
        plan: Plan,
        state: String,
        children: Vec<TaskSpec>,
        pace_due_at_ms: Option<u64>,
    },
    /// It is over: it is set to end with `result` in one write.
    Close { plan: Plan, result: TaskResult },
}

/// A parent closed: set to end with `result` in one write.
#[derive(Debug)]
pub(crate) struct Closed {
    pub plan: Plan,
    pub result: TaskResult,
}

impl From<Closed> for Turned {
    fn from(Closed { plan, result }: Closed) -> Self {
        Turned::Close { plan, result }
    }
}

/// Why a parent is closed before it is over by its own rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cut {
    /// In words.
    pub why: String,
    pub reason: FailureReason,
}

impl Cut {
    /// The parent's failure, when it got nothing, saying `message`.
    pub(crate) fn failure(&self, message: String) -> Failure {
        Failure::new(self.reason, message)
    }
}

/// A parent's plan as its first turn writes it.
pub(crate) fn first_plan(spec: &TaskSpec, now_ms: u64) -> Plan {
    Plan {
        site: SiteKeys {
            origin: spec.origin.clone(),
            template: None,
        },
        steps: Vec::new(),
        heard: Vec::new(),
        late: None,
        planned_at_ms: now_ms,
        notes: vec![spec.country_chosen.note(&spec.country)],
        site_actions: None,
    }
}

/// Why the parent `task` closes before it is over by its own rules.
pub(crate) fn cut_of(task: &TaskSnapshot) -> Option<Cut> {
    let spec = &task.spec;
    if task.deadline_passed {
        return Some(Cut {
            why: format!(
                "its task's time ran out ({} ms)",
                spec.deadline_at_ms.saturating_sub(spec.created_at_ms)
            ),
            reason: FailureReason::Timeout,
        });
    }
    (traffic_left(spec, task.traffic_bytes) == 0).then(|| Cut {
        why: format!(
            "its task reached its limit of traffic: {} bytes sent and received through the exits, of {}",
            task.traffic_bytes, spec.traffic_limit_bytes
        ),
        reason: FailureReason::UsageLimit,
    })
}

/// What a parent asks a child for.
pub(crate) struct Child<'a> {
    pub url: &'a str,
    pub formats: Vec<Format>,
    pub selectors: Selectors,
}

/// The child `id` the parent `parent`, having used `used` bytes of its traffic, makes of `ask` at
/// `now_ms`.
///
/// # Errors
/// Its address does not parse.
pub(crate) fn child(
    parent: &TaskSpec,
    used: u64,
    id: TaskId,
    ask: Child<'_>,
    now_ms: u64,
    deadline_at_ms: u64,
) -> Result<TaskSpec, url::ParseError> {
    let url = Url::parse(ask.url)?;
    Ok(TaskSpec {
        id,
        type_spec: TaskTypeSpec::Scrape,
        parent: Some(parent.id),
        url: ask.url.to_owned(),
        original_url: ask.url.to_owned(),
        origin: url.origin().ascii_serialization(),
        formats: ask.formats,
        country: parent.country.clone(),
        country_chosen: parent.country_chosen.clone(),
        actions: Vec::new(),
        selectors: ask.selectors,
        deadline_at_ms,
        traffic_limit_bytes: TRAFFIC_LIMIT_BYTES.min(traffic_left(parent, used)),
        created_at_ms: now_ms,
        reply_to: None,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/services/parent/mod.rs"]
mod tests;
