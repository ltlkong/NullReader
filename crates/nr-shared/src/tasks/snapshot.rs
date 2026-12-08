//! What a task's live data reads as ([`TaskSnapshot`]): its fields' names ([`fields`]) and how
//! they are read ([`snapshot_of`]), one way for every backend.

use std::collections::HashMap;

use crate::model::{
    ChildEnd, Failure, GivenUpStep, LiveState, ParseRecord, ParseSpec, Plan, StepId, StepRecord,
    TaskResult, TaskSpec,
};

/// Everything a task has accumulated in its live data so far.
#[derive(Debug, Clone)]
pub struct TaskSnapshot {
    /// The request as accepted.
    pub spec: TaskSpec,
    /// Where the task stands in its live data, when it holds that.
    pub status: Option<LiveState>,
    /// The plan (in the live data it still carries the proxy URLs the scrapers need).
    pub plan: Option<Plan>,
    /// How many times the planner wrote the plan ([`fields::PLANNED`]): 0 before any.
    pub planned: u64,
    /// How many times the task was handed back ([`fields::ENDS`]).
    pub ends: u64,
    /// The task's result, once it is set to end.
    pub result: Option<TaskResult>,
    /// The record of every step that reported, ordered by step id.
    pub attempts: Vec<StepRecord>,
    /// Every step given up without a record, ordered by step id.
    pub given_up: Vec<GivenUpStep>,
    /// The step its scraper told late ([`fields::LATE`]).
    pub late: Option<StepId>,
    /// The step that won the task ([`fields::WINNER`]).
    pub winner: Option<StepId>,
    /// Every parse the win set, with its record once it has one, ordered by step and parser type.
    pub parses: Vec<Parse>,
    /// The task's deadline fell due ([`fields::DEADLINE`]).
    pub deadline_passed: bool,
    /// The bytes the task's steps reported they sent and received through the exits
    /// ([`fields::TRAFFIC`]).
    pub traffic_bytes: u64,
    /// A crawl's or a map's: the ends of its children not heard yet, in the order they came
    /// ([`fields::CHILD_END`]).
    pub child_ends: Vec<ChildEnd>,
    /// A parent's: its state as its last turn kept it (JSON, its module's own;
    /// [`fields::PARENT_STATE`]).
    pub parent_state: Option<String>,
}

impl TaskSnapshot {
    /// The counters the planner's writes are checked against, as read.
    pub fn counters(&self) -> Counters {
        Counters {
            planned: self.planned,
            ends: self.ends,
        }
    }

    /// The address the task's page replied at: its winning step's.
    pub fn replied_url(&self) -> Option<&str> {
        let won = self.winner?;
        let step = self.attempts.iter().find(|a| a.step_id == won)?;
        Some(step.url.as_str())
    }
}

/// The counters a planner read of a task ([`TaskSnapshot::counters`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counters {
    /// [`fields::PLANNED`]: how many times the plan was written.
    pub planned: u64,
    /// [`fields::ENDS`]: how many times the task was handed back.
    pub ends: u64,
}

/// A parse a step's win set ([`fields::PARSE`]), with its record ([`fields::PARSED`]) once it has
/// one.
#[derive(Debug, Clone)]
pub struct Parse {
    /// What the parse is.
    pub spec: ParseSpec,
    /// Its parser's report.
    pub record: Option<ParseRecord>,
}

/// Names of the bookkeeping fields in the task's live data.
pub mod fields {
    use crate::model::StepId;

    /// Where the task stands (value: its name, `LiveState::as_str`).
    pub const STATUS: &str = "status";
    /// The request as accepted (value: `TaskSpec` JSON).
    pub const SPEC: &str = "spec";
    /// The plan, as the planner's last write stored it (value: `Plan` JSON).
    pub const PLAN: &str = "plan";
    /// The task's result, once it is set to end (value: `TaskResult` JSON).
    pub const RESULT: &str = "result";
    /// The step that won the task (value: its id), set once.
    pub const WINNER: &str = "winner";
    /// Prefix of the per-step record fields (`attempt:<step>`).
    pub const ATTEMPT: &str = "attempt:";
    /// Prefix of the parses the win set (`parse:<parser>`; value: `ParseSpec` JSON).
    pub const PARSE: &str = "parse:";
    /// Prefix of the parses' records (`parsed:<parser>`; value: `ParseRecord` JSON), each set once.
    pub const PARSED: &str = "parsed:";

    /// How many times the planner wrote the plan, each write adding one.
    pub const PLANNED: &str = "p:planned";
    /// How many times the task was handed back: one added by every write that records what happened
    /// to it.
    pub const ENDS: &str = "p:ends";
    /// Set once the task's deadline fell due.
    pub const DEADLINE: &str = "p:deadline";
    /// The bytes the task's steps reported they sent and received through the exits, each step's
    /// added with its first report.
    pub const TRAFFIC: &str = "traffic";
    /// A parent's: its state, as its last turn kept it.
    pub const PARENT_STATE: &str = "parent_state";
    /// A crawl's or a map's: how many of its children ended, each end numbered by it
    /// ([`CHILD_END`]).
    pub const CHILDREN_ENDED: &str = "c:ended";
    /// Prefix of a crawl's or a map's children's ends not heard yet (`c:end:<n>`, numbered by
    /// [`CHILDREN_ENDED`] from 1; value: `ChildEnd` JSON), each set by the write that stores the
    /// child and taken out by the parent's next turn.
    pub const CHILD_END: &str = "c:end:";
    /// The step its scraper told late ([`crate::model::Step::late_after_ms`]), set once.
    pub const LATE: &str = "p:late";
    /// Prefix of the fields recording each step the planner's write set in its pool.
    pub const ITEM: &str = "p:item:";
    /// Prefix of the fields recording each parse the win set in its pool.
    pub const PARSE_ITEM: &str = "p:parse:";
    /// Prefix of the per-step failure fields: its failure reported, or its being given up.
    pub const FAIL: &str = "p:fail:";

    /// A step's record (value: `StepRecord` JSON).
    pub fn attempt(step: StepId) -> String {
        format!("{ATTEMPT}{step}")
    }

    /// A step set in its pool ([`ITEM`]).
    pub fn item(step: StepId) -> String {
        format!("{ITEM}{step}")
    }

    /// A step's failure ([`FAIL`]).
    pub fn fail(step: StepId) -> String {
        format!("{FAIL}{step}")
    }

    /// The parse of parser type `parser` ([`PARSE`]).
    pub fn parse(parser: &str) -> String {
        format!("{PARSE}{parser}")
    }

    /// The record of the parse of parser type `parser` ([`PARSED`]).
    pub fn parsed(parser: &str) -> String {
        format!("{PARSED}{parser}")
    }

    /// The parse of parser type `parser` set in its pool ([`PARSE_ITEM`]).
    pub fn parse_item(parser: &str) -> String {
        format!("{PARSE_ITEM}{parser}")
    }

    /// A child's end, the `n`th ([`CHILD_END`]).
    pub fn child_end(n: u64) -> String {
        format!("{CHILD_END}{n}")
    }
}

/// The plan's steps with a failure recorded ([`fields::fail`]) and no record.
///
/// # Errors
/// [`serde_json::Error`] when such a step's recorded failure does not decode.
#[expect(
    clippy::implicit_hasher,
    reason = "a task's fields as every backend reads them, into std's map"
)]
pub fn given_up_steps(
    plan: &Plan,
    attempts: &[StepRecord],
    fields: &HashMap<String, String>,
) -> Result<Vec<GivenUpStep>, serde_json::Error> {
    let mut given_up = Vec::new();
    for step in &plan.steps {
        if attempts.iter().any(|a| a.step_id == step.id) {
            continue;
        }
        if let Some(raw) = fields.get(&self::fields::fail(step.id)) {
            given_up.push(GivenUpStep {
                step_id: step.id,
                failure: serde_json::from_str::<Failure>(raw)?,
            });
        }
    }
    given_up.sort_by_key(|g| g.step_id);
    Ok(given_up)
}

/// The snapshot in a task's live fields, if it still has its spec.
///
/// # Errors
/// [`FieldUnread`], naming the field that does not read, and why.
#[expect(
    clippy::implicit_hasher,
    reason = "a task's fields as every backend reads them, into std's map"
)]
pub fn snapshot_of(
    mut fields: HashMap<String, String>,
) -> Result<Option<TaskSnapshot>, FieldUnread> {
    use self::fields as named;
    let Some(spec) = fields.remove(named::SPEC) else {
        return Ok(None);
    };
    let read = |name: &str, err| FieldUnread::decoding(name, err);
    let spec: TaskSpec = serde_json::from_str(&spec).map_err(|e| read(named::SPEC, e))?;
    let plan: Option<Plan> = json(fields.remove(named::PLAN)).map_err(|e| read(named::PLAN, e))?;
    let result: Option<TaskResult> =
        json(fields.remove(named::RESULT)).map_err(|e| read(named::RESULT, e))?;
    let status = fields
        .remove(named::STATUS)
        .map(|raw| status_of(&raw))
        .transpose()?;
    let mut attempts = Vec::new();
    let mut parses = Vec::new();
    let mut child_ends = Vec::new();
    for (name, raw) in &fields {
        if name.starts_with(named::ATTEMPT) {
            let attempt: StepRecord = serde_json::from_str(raw).map_err(|e| read(name, e))?;
            attempts.push(attempt);
        } else if let Some(n) = name.strip_prefix(named::CHILD_END) {
            let n: u64 = n
                .parse()
                .map_err(|_| FieldUnread::said(format!("{name}: {n:?} is no number")))?;
            let end: ChildEnd = serde_json::from_str(raw).map_err(|e| read(name, e))?;
            child_ends.push((n, end));
        } else if let Some(parser) = name.strip_prefix(named::PARSE) {
            let spec: ParseSpec = serde_json::from_str(raw).map_err(|e| read(name, e))?;
            let recorded = named::parsed(parser);
            let record: Option<ParseRecord> = fields
                .get(&recorded)
                .map(|raw| serde_json::from_str(raw))
                .transpose()
                .map_err(|e| read(&recorded, e))?;
            parses.push(Parse { spec, record });
        }
    }
    attempts.sort_by_key(|a| a.step_id);
    child_ends.sort_by_key(|(n, _)| *n);
    parses.sort_by(|a, b| (a.spec.step_id, &a.spec.parser).cmp(&(b.spec.step_id, &b.spec.parser)));
    let given_up = match &plan {
        Some(plan) => given_up_steps(plan, &attempts, &fields)
            .map_err(|e| FieldUnread::decoding("a step's failure", e))?,
        None => Vec::new(),
    };
    let step = |name: &str| {
        fields
            .get(name)
            .map(|step| {
                step.parse::<StepId>()
                    .map_err(|_| FieldUnread::said(format!("{name}: {step:?} is no step")))
            })
            .transpose()
    };
    let count = |name: &str| {
        counter(fields.get(name).map(String::as_str))
            .map_err(|e| FieldUnread::said(format!("{name}: {e}")))
    };
    Ok(Some(TaskSnapshot {
        spec,
        status,
        plan,
        planned: count(named::PLANNED)?,
        ends: count(named::ENDS)?,
        result,
        attempts,
        given_up,
        late: step(named::LATE)?,
        winner: step(named::WINNER)?,
        parses,
        deadline_passed: fields.contains_key(named::DEADLINE),
        traffic_bytes: count(named::TRAFFIC)?,
        child_ends: child_ends.into_iter().map(|(_, end)| end).collect(),
        parent_state: fields.get(named::PARENT_STATE).cloned(),
    }))
}

/// A task's field that does not read ([`snapshot_of`]).
#[derive(Debug, thiserror::Error)]
#[error("{what}")]
pub struct FieldUnread {
    what: String,
    #[source]
    source: Option<serde_json::Error>,
}

impl FieldUnread {
    fn said(what: String) -> Self {
        Self { what, source: None }
    }

    fn decoding(name: &str, err: serde_json::Error) -> Self {
        Self {
            what: format!("{name}: does not decode"),
            source: Some(err),
        }
    }
}

/// Where a task stands, as its status field holds it: one that is no live state is the error.
pub(crate) fn status_of(raw: &str) -> Result<LiveState, FieldUnread> {
    raw.parse()
        .map_err(|_| FieldUnread::said(format!("{}: {raw:?} is no live state", fields::STATUS)))
}

/// A counter field's value: absent, 0; one that is not a count is the error.
///
/// # Errors
/// A message quoting the value when it is not a whole number: `"…" is no count`.
pub fn counter(raw: Option<&str>) -> Result<u64, String> {
    match raw {
        None => Ok(0),
        Some(n) => n.parse().map_err(|_| format!("{n:?} is no count")),
    }
}

pub(crate) fn json<T: serde::de::DeserializeOwned>(
    raw: Option<String>,
) -> Result<Option<T>, serde_json::Error> {
    raw.map(|r| serde_json::from_str(&r)).transpose()
}

#[cfg(test)]
#[path = "../../tests/unit/tasks/snapshot.rs"]
mod tests;
