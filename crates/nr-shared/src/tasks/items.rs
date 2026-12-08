//! Pool items for planned steps and won parses, and the jobs their claims
//! build. Pure.
//!
//! One item per step in its scraper kind's pool and one per parse in its
//! parser type's pool, id `<task_id>:<step_id>`; warm-route steps are tagged
//! with the instance holding the warm state. Items hold nothing else: the
//! claim reads the task and builds the job ([`picked_step`],
//! [`picked_parse`]), so no URL, exit, session, action or document key is
//! copied into pools.

use std::collections::HashMap;

use crate::model::{
    Delivers, Loads, ParseSpec, Plan, Route, ScrapeJob, Step, StepId, StepRecord, StoredDocument,
    StoredSheet, StoredSnapshot, TaskId, TaskSpec, UploadSpec,
};
use crate::pool::{self, PoolItem, Work};
use crate::producer::Conversion;
use crate::proxy_pool::ExitAddress;

use super::context::{StepStart, TaskContext};
use super::due;
use super::snapshot::{counter, fields};
use super::store::{PickedParse, PickedStep};

/// Pool item id of a step.
pub fn item_id(task_id: TaskId, step_id: StepId) -> String {
    format!("{task_id}:{step_id}")
}

/// A step set in its pool: the pool, the item, when its lease ends, and the
/// seed it runs through.
#[derive(Debug, Clone)]
pub struct StepOffer {
    /// The step.
    pub step: StepId,
    /// The pool of the step's scraper kind.
    pub pool: String,
    /// The step's item in that pool.
    pub item: PoolItem,
    /// The step's deadline plus the report margin ([`due::lease_end`]).
    pub lease_end_ms: u64,
    /// The exit's address the step goes out through ([`Step::proxy`]),
    /// which it runs through from the write that sets it until the write
    /// that ends it, or its lease end; none for a step out directly, which
    /// counts nowhere.
    pub address: Option<ExitAddress>,
}

/// A parse set in its parser's pool by its step's win: its spec, kept in
/// the task, its pool and its item. It has no lease: the task's deadline
/// ends it, naming it when it still runs.
#[derive(Debug, Clone)]
pub struct ParseOffer {
    /// What the parse is, as the task keeps it.
    pub spec: ParseSpec,
    /// The pool of its parser type.
    pub pool: String,
    /// Its item in that pool (untagged).
    pub item: PoolItem,
}

/// The parses a win of step `o` sets: one for each parser's share of the
/// step of the kind its file came as (`conversions`, of its plan's
/// `Step::work`), of the file the step stored for them, each given the
/// task's deadline.
pub(super) fn parse_offers(
    spec: &TaskSpec,
    o: &StepRecord,
    document: &StoredDocument,
    conversions: &[Conversion],
) -> Vec<ParseOffer> {
    let read = Read {
        step: o.step_id,
        url: Some(&o.url),
        storage_key: &document.storage_key,
        charset: document.charset.as_deref(),
        snapshots: &document.snapshots,
        sheets: &document.sheets,
    };
    offers(spec, &read, conversions)
}

/// The step an upload's parses name: their document is the uploaded file, which no step fetched.
pub const UPLOAD_STEP: StepId = 0;

/// The parses a parse task sets as it is made: one for each parser's share of its uploaded file
/// `upload` (`conversions`, of the file's kind), with no address, each given the task's deadline.
pub(super) fn upload_offers(
    spec: &TaskSpec,
    upload: &UploadSpec,
    conversions: &[Conversion],
) -> Vec<ParseOffer> {
    let read = Read {
        step: UPLOAD_STEP,
        url: None,
        storage_key: &upload.storage_key,
        charset: upload.charset.as_deref(),
        snapshots: &[],
        sheets: &[],
    };
    offers(spec, &read, conversions)
}

/// The file the parses of a task read, and the step that names them.
struct Read<'a> {
    step: StepId,
    url: Option<&'a str>,
    storage_key: &'a str,
    charset: Option<&'a str>,
    snapshots: &'a [StoredSnapshot],
    sheets: &'a [StoredSheet],
}

/// One parse of `read` for each of `conversions`, each given task `spec`'s deadline.
fn offers(spec: &TaskSpec, read: &Read<'_>, conversions: &[Conversion]) -> Vec<ParseOffer> {
    conversions
        .iter()
        .map(|c| ParseOffer {
            spec: ParseSpec {
                task_id: spec.id,
                step_id: read.step,
                parser: c.parser.clone(),
                content: c.content.clone(),
                url: read.url.map(str::to_owned),
                storage_key: read.storage_key.to_owned(),
                charset: read.charset.map(str::to_owned),
                formats: c.formats.clone(),
                deadline_at_ms: spec.deadline_at_ms,
                snapshots: read.snapshots.to_vec(),
                sheets: read.sheets.to_vec(),
            },
            pool: pool::parses(&c.parser),
            item: PoolItem {
                id: item_id(spec.id, read.step),
                tag: None,
            },
        })
        .collect()
}

/// The items of the plan's steps from `from` on, each set in its pool at
/// its [`Step::offered_at_ms`].
pub(super) fn step_offers(spec: &TaskSpec, plan: &Plan, from: usize) -> Vec<StepOffer> {
    plan.steps
        .iter()
        .skip(from)
        // A cached route's step is the planner's to run, through no pool.
        .filter(|step| !matches!(step.route, Route::Cached { .. }))
        .map(|step| StepOffer {
            step: step.id,
            pool: pool::steps(&step.scraper),
            // A warm route's step is the instance's that holds its warm
            // state, and no other's: its tag names that instance.
            item: PoolItem {
                id: item_id(spec.id, step.id),
                tag: match &step.route {
                    Route::Warm { instance } => Some(instance.clone()),
                    Route::New | Route::Session(_) | Route::Cached { .. } => None,
                },
            },
            lease_end_ms: due::lease_end(deadline(spec, step)),
            address: step.proxy.as_ref().map(ExitAddress::of),
        })
        .collect()
}

/// A step's deadline: its own time from when it was set in its pool, never
/// past the task's deadline.
fn deadline(spec: &TaskSpec, step: &Step) -> u64 {
    spec.deadline_at_ms
        .min(step.offered_at_ms.saturating_add(step.timeout_ms))
}

/// The step of item `id` as a scraper's claim reads it: its job built
/// from its task's fields as the claim read them (`live`: every field but
/// the steps' records), and whether it was cancelled before it started.
/// [`Work::Gone`] when the task is gone; [`Work::Unread`], saying why, when
/// the item or the task does not read or the step's job does not build.
/// What every backend's claim of steps makes of what it read
/// ([`super::TaskStore::claim_steps`]).
#[expect(
    clippy::implicit_hasher,
    reason = "a task's fields as every backend reads them, into std's map"
)]
pub fn picked_step(
    id: &str,
    mut live: HashMap<String, String>,
    canceled: bool,
) -> Work<PickedStep> {
    let Some(spec) = live.remove(fields::SPEC) else {
        return Work::Gone;
    };
    let mut read = || -> Result<PickedStep, String> {
        let step: StepId = id
            .rsplit_once(':')
            .and_then(|(_, step)| step.parse().ok())
            .ok_or_else(|| format!("{id:?} names no step"))?;
        let spec: TaskSpec =
            serde_json::from_str(&spec).map_err(|e| format!("{}: {e}", fields::SPEC))?;
        let plan = live
            .remove(fields::PLAN)
            .ok_or_else(|| "its task has no plan".to_string())?;
        let plan: Plan =
            serde_json::from_str(&plan).map_err(|e| format!("{}: {e}", fields::PLAN))?;
        let job = claimed_job(&spec, &plan, step, &live)?;
        Ok(PickedStep {
            job,
            start: StepStart {
                spec: Some(spec),
                plan: Some(plan),
                canceled,
                background: false,
            },
        })
    };
    match read() {
        Ok(picked) => Work::Read(picked),
        Err(why) => Work::Unread(why),
    }
}

/// The parse of item `id` in the pool of parser type `parser`, as a
/// parser's claim reads it: built from its task's fields as the claim read
/// them (`live`: the spec, the plan and the parses set), with the context
/// of its task ([`TaskContext`]), and whether it was cancelled before it
/// started (its task ended). [`Work::Gone`] when the task is gone;
/// [`Work::Unread`], saying why, when the task does not read or set no
/// such parse. What every backend's claim of parses makes of what it read
/// ([`super::TaskStore::claim_parses`]).
#[expect(
    clippy::implicit_hasher,
    reason = "a task's fields as every backend reads them, into std's map"
)]
pub fn picked_parse(
    id: &str,
    parser: &str,
    mut live: HashMap<String, String>,
    canceled: bool,
) -> Work<PickedParse> {
    let Some(spec) = live.remove(fields::SPEC) else {
        return Work::Gone;
    };
    let read = || -> Result<PickedParse, String> {
        let spec: TaskSpec =
            serde_json::from_str(&spec).map_err(|e| format!("{}: {e}", fields::SPEC))?;
        let plan: Option<Plan> = live
            .get(fields::PLAN)
            .map(|plan| serde_json::from_str(plan))
            .transpose()
            .map_err(|e| format!("{}: {e}", fields::PLAN))?;
        let field = fields::parse(parser);
        let parse = live
            .get(&field)
            .ok_or_else(|| format!("{id:?}: its task set no parse for parser {parser}"))?;
        let parse: ParseSpec = serde_json::from_str(parse).map_err(|e| format!("{field}: {e}"))?;
        Ok(PickedParse {
            context: TaskContext::new(&spec, plan),
            spec: parse,
            canceled,
        })
    };
    match read() {
        Ok(picked) => Work::Read(picked),
        Err(why) => Work::Unread(why),
    }
}

/// The job of step `step_id`, as a scraper's claim builds it from what the
/// task holds: its spec and plan (the step's deadline is counted from when
/// it was set in its pool), and the traffic its steps used
/// ([`fields::TRAFFIC`]), of which the step is given what is left. Whether
/// it captures a session is the plan's ([`Step::capture_session`]), copied
/// as it is. An error when the plan has no such step or the traffic does
/// not read.
fn claimed_job(
    spec: &TaskSpec,
    plan: &Plan,
    step_id: StepId,
    live: &HashMap<String, String>,
) -> Result<ScrapeJob, String> {
    let step = plan
        .step(step_id)
        .ok_or_else(|| format!("its plan has no step {step_id}"))?;
    let used = counter(live.get(fields::TRAFFIC).map(String::as_str))
        .map_err(|e| format!("{}: {e}", fields::TRAFFIC))?;
    let (actions, site_actions) = match &plan.site_actions {
        Some(given) => (given.steps.clone(), Some(given.id.clone())),
        None => (spec.actions.clone(), None),
    };
    Ok(ScrapeJob {
        task_id: spec.id,
        step_id: step.id,
        delivers: Delivers::Page,
        loads: Loads::Whole,
        url: spec.url.clone().ok_or("its task has no address")?,
        site: plan.site.clone(),
        country: Some(spec.country),
        proxy: step.proxy.clone(),
        route: step.route.clone(),
        capture_session: step.capture_session,
        session_keep_ms: None,
        actions,
        site_actions,
        may_ask_outside: false,
        sheets: step.sheets,
        deadline_at_ms: deadline(spec, step),
        traffic_left_bytes: super::traffic_left(spec, used),
    })
}

#[cfg(test)]
#[path = "../../tests/support/tasks/items.rs"]
pub(super) mod sample;
#[cfg(test)]
#[path = "../../tests/unit/tasks/items.rs"]
mod tests;
