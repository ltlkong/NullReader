//! A scrape served from the page an earlier task's step stored: the key its page is found by
//! ([`cache_key`]), what a stored step holds and whether that serves a task ([`Holds`]), what a
//! finished task's row says of the page it fetched ([`fetched`]), and the record of a step served
//! from a stored page ([`served`]).

use serde::Serialize;
use xxhash_rust::xxh3::xxh3_128;

use super::TaskSnapshot;
use crate::model::{
    Action, ContentKind, Country, Failure, Format, RouteState, ServedFrom, SiteKeys, StepId,
    StepRecord, TaskId, TaskResult, TaskSpec, TaskTypeSpec, Timings,
};
use crate::producer::Assignment;

/// What makes two scrapes ask for the same page, as their cache key hashes it.
#[derive(Serialize)]
struct SamePage<'a> {
    url: &'a str,
    country: Country,
    actions: &'a [Action],
}

/// The key of the page scrape `spec` asks for: its URL as cleaned, its country and its actions, as
/// parsed and in their order; none for any other task. Formats and selectors are not in it: the
/// parses make them of the stored document.
pub fn cache_key(spec: &TaskSpec) -> Option<String> {
    if !matches!(spec.type_spec, TaskTypeSpec::Scrape) {
        return None;
    }
    let same = SamePage {
        url: spec.url.as_deref()?,
        country: spec.country,
        actions: &spec.actions,
    };
    let json = serde_json::to_vec(&same).expect("a request's own fields serialize");
    Some(format!("{:032x}", xxh3_128(&json)))
}

/// How the stored document is named among what a step holds ([`Holds::names`]): a format's name
/// holds no `:`.
const DOCUMENT: &str = "document:";
/// How the style sheets read beside the document are named among what a step holds.
const SHEETS: &str = "sheets:";

/// What a step that delivered its page holds for a later task: the formats of its own artifacts,
/// the kind of the document it stored for its parses, when it stored one, and whether it read the
/// style sheets the page links to beside it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Holds {
    /// The formats of the artifacts the step stored itself.
    pub formats: Vec<Format>,
    /// The kind of the document it stored for its parses; none when its task needed no parse.
    pub document: Option<ContentKind>,
    /// The step read the style sheets its page links to ([`crate::model::Step::sheets`]), however
    /// many it found: its parses could read how the page looks.
    pub sheets: bool,
}

impl Holds {
    /// What step record `o` holds, `sheets` whether its plan had it read its page's style sheets.
    pub fn of(o: &StepRecord, sheets: bool) -> Self {
        let document = o.document.as_ref().map(|d| d.content.clone());
        Self {
            formats: o.artifacts.iter().map(|a| a.format.clone()).collect(),
            sheets: sheets && document.is_some(),
            document,
        }
    }

    /// Whether it serves a task whose formats `work` divides on its step's kind
    /// ([`crate::producer::matching::assign`]): every format the kind makes itself held as an
    /// artifact, and, when a format needs a parse, a document of a kind the parses make every such
    /// format of, with its style sheets read when a parse reads how the page looks (`looks`,
    /// [`crate::registry::Snapshot::reads_looks`]).
    pub fn serves(&self, work: &Assignment, looks: bool) -> bool {
        if !work.own.iter().all(|format| self.formats.contains(format)) {
            return false;
        }
        if work.conversions.is_empty() {
            return true;
        }
        if looks && !self.sheets {
            return false;
        }
        let Some(kind) = &self.document else {
            return false;
        };
        let parsed: Vec<&Format> = work.of_kind(kind).flat_map(|c| &c.formats).collect();
        work.formats()
            .iter()
            .filter(|format| !work.own.contains(format))
            .all(|format| parsed.contains(&format))
    }

    /// As a row keeps it: each format's name, the document as `document:<kind>`, and its style
    /// sheets read as `sheets:`.
    pub fn names(&self) -> Vec<String> {
        self.formats
            .iter()
            .map(|format| format.as_str().to_string())
            .chain(self.document.iter().map(|kind| format!("{DOCUMENT}{kind}")))
            .chain(self.sheets.then(|| SHEETS.to_string()))
            .collect()
    }

    /// As a row's names say it ([`Holds::names`]).
    ///
    /// # Errors
    /// The message of the first name that is no format's, no document's and not the sheets'.
    pub fn of_names(names: &[String]) -> Result<Self, String> {
        let mut holds = Self::default();
        for name in names {
            if name == SHEETS {
                holds.sheets = true;
                continue;
            }
            match name.strip_prefix(DOCUMENT) {
                Some(kind) => holds.document = Some(ContentKind::parse(kind)?),
                None => holds.formats.push(Format::parse(name)?),
            }
        }
        Ok(holds)
    }
}

/// What a finished task's row says of the page its own step fetched, for later tasks to be served
/// from ([`fetched`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The page's key ([`cache_key`]).
    pub key: String,
    /// The step that fetched it: the task's winner.
    pub step: StepId,
    /// When that step fetched it: when its scraper claimed it (unix ms).
    pub fetched_at_ms: u64,
    /// What that step holds.
    pub holds: Holds,
}

/// What task `snapshot`, ending as `result`, says of the page it fetched: only a scrape that
/// succeeded by a step of its own that fetched the page, never one served from a stored page.
pub fn fetched(snapshot: &TaskSnapshot, result: &TaskResult) -> Option<Fetched> {
    if !matches!(result, TaskResult::Success { .. }) {
        return None;
    }
    let key = cache_key(&snapshot.spec)?;
    let winner = snapshot.winner?;
    let o = snapshot.attempts.iter().find(|a| a.step_id == winner)?;
    if !o.ok() || o.served_from.is_some() {
        return None;
    }
    Some(Fetched {
        key,
        step: winner,
        fetched_at_ms: o.claimed_at_ms,
        holds: Holds::of(o, read_sheets(snapshot, winner)),
    })
}

/// Whether task `snapshot`'s plan had step `step` read its page's style sheets.
fn read_sheets(snapshot: &TaskSnapshot, step: StepId) -> bool {
    snapshot
        .plan
        .as_ref()
        .and_then(|plan| plan.step(step))
        .is_some_and(|step| step.sheets)
}

/// A stored page a lookup found: the step that fetched it, what it holds, and its record.
#[derive(Debug, Clone)]
pub struct StoredPage {
    /// The step that fetched it, and when.
    pub from: ServedFrom,
    /// What that step holds.
    pub holds: Holds,
    /// That step's record, as its task's row keeps it.
    pub record: StepRecord,
}

/// The record of step `step` of task `task`, planned on `site`, served at `now_ms` from `page` for
/// the formats `work` divides: the earlier step's page under the new ids, its storage keys
/// referenced (its own artifacts of the formats the kind makes itself, its document when a format
/// needs a parse), with no exit, no traffic and no time.
pub fn served(
    page: &StoredPage,
    task: TaskId,
    step: StepId,
    site: &SiteKeys,
    work: &Assignment,
    now_ms: u64,
) -> StepRecord {
    let earlier = &page.record;
    StepRecord {
        url: earlier.url.clone(),
        http_status: earlier.http_status,
        verdict: earlier.verdict.clone(),
        answer: earlier.answer,
        bytes: earlier.bytes,
        artifacts: earlier
            .artifacts
            .iter()
            .filter(|a| work.own.contains(&a.format))
            .cloned()
            .collect(),
        document: earlier
            .document
            .clone()
            .filter(|_| !work.conversions.is_empty()),
        ..unserved(page, task, step, site, now_ms)
    }
}

/// The record of step `step` of task `task`, planned on `site`, that found `page` gone at `now_ms`,
/// failed with `failure`.
pub fn gone(
    page: &StoredPage,
    task: TaskId,
    step: StepId,
    site: &SiteKeys,
    now_ms: u64,
    failure: Failure,
) -> StepRecord {
    StepRecord {
        failure: Some(failure),
        ..unserved(page, task, step, site, now_ms)
    }
}

/// What a step run from `page` is before its page: its ids, its kind, its state, and when it ran.
fn unserved(
    page: &StoredPage,
    task: TaskId,
    step: StepId,
    site: &SiteKeys,
    now_ms: u64,
) -> StepRecord {
    StepRecord {
        task_id: task,
        step_id: step,
        scraper: page.record.scraper.clone(),
        instance: String::new(),
        claimed_at_ms: now_ms,
        url: page.record.url.clone(),
        site: site.clone(),
        proxy_id: None,
        site_token: None,
        state: RouteState::Cached,
        identity: None,
        http_status: None,
        verdict: None,
        page_opened: false,
        passed_check: None,
        stopped_on: None,
        answer: None,
        failure: None,
        timings: Timings::default(),
        bytes: 0,
        traffic_bytes: 0,
        artifacts: Vec::new(),
        document: None,
        not_made: Vec::new(),
        session_captured: None,
        capture_failure: None,
        requests: None,
        loops: Vec::new(),
        notes: Vec::new(),
        late: None,
        served_from: Some(page.from),
    }
}

/// The storage key whose presence tells whether the files of `record`, a step served from a stored
/// page, are still there: its document's, else its first artifact's (a task's files are removed
/// together, by its prefix).
pub fn checked_key(record: &StepRecord) -> Option<&str> {
    record
        .document
        .as_ref()
        .map(|d| d.storage_key.as_str())
        .or_else(|| record.artifacts.first().map(|a| a.storage_key.as_str()))
}

#[cfg(test)]
#[path = "../../tests/unit/tasks/cache.rs"]
mod tests;
