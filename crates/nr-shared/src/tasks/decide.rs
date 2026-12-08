//! The rules of a task's outcome.

use std::collections::HashMap;

use super::ends::{self, Ends};
use super::snapshot::TaskSnapshot;
use crate::model::{
    Failure, FailureReason, NotMade, ParseRecord, ParseSpec, Step, StepRecord, TaskEnd, TaskResult,
    TaskSpec,
};
use crate::producer::Conversion;

/// Where a task with a winner stands ([`won`]).
#[derive(Debug, Clone)]
pub enum Won {
    /// A parse its win set has not recorded yet: the task waits for it.
    Parsing,
    /// Every parse recorded: the task's result (`success`, or `failed` with the first parse that
    /// failed).
    Done(Box<TaskResult>),
}

/// Whether a step that reports success delivered its whole share.
///
/// # Errors
/// The failure the step's report is kept with when it falls short.
pub(super) fn delivered(
    spec: &TaskSpec,
    step: &Step,
    o: &StepRecord,
) -> Result<Vec<Conversion>, Failure> {
    let kind = step.scraper.as_str();
    let short = |message: String| Err(Failure::new(FailureReason::Engine, message));
    if !(o.whole() || o.sites_answer()) {
        return short(format!(
            "step {} of {kind} reported success without a page judged whole",
            o.step_id
        ));
    }
    let work = &step.work;
    let planned = work.formats();
    if let Some(format) = spec.formats.iter().find(|format| !planned.contains(format)) {
        return Err(Failure::internal(format!(
            "step {} was planned with no one to make {format}",
            o.step_id
        )));
    }
    let parses: Vec<Conversion> = match &o.document {
        Some(document) => work.of_kind(&document.content).cloned().collect(),
        None => Vec::new(),
    };
    if let Some(document) = &o.document
        && parses.is_empty()
    {
        return short(format!(
            "step {} of {kind} stored a {} file for parses its plan does not give that kind",
            o.step_id, document.content
        ));
    }
    for format in &spec.formats {
        let made = o.artifacts.iter().filter(|a| a.format == *format).count();
        let own = work.own.contains(format);
        let parsed = parses.iter().any(|c| c.formats.contains(format));
        let not_made = o.not_made.iter().filter(|n| n.format == *format).count();
        let accounted = usize::from(own && made > 0) + usize::from(parsed) + not_made;
        if made > 1 || (made == 1 && !own) {
            return short(format!(
                "step {} of {kind} reported {made} {format} artifacts, its own share being {}",
                o.step_id,
                if own { "one" } else { "none" }
            ));
        }
        if accounted != 1 {
            return short(format!(
                "step {} of {kind} reported success with {format} made or not made {accounted} times",
                o.step_id
            ));
        }
    }
    if let Some(extra) = o
        .artifacts
        .iter()
        .find(|a| !spec.formats.contains(&a.format))
    {
        return short(format!(
            "step {} of {kind} reported an artifact for {}, which is not its own share",
            o.step_id, extra.format
        ));
    }
    Ok(parses)
}

/// A parse's record as it is kept.
pub(super) fn parsed(parse: &ParseSpec, mut record: ParseRecord) -> ParseRecord {
    if !record.ok() {
        return record;
    }
    let short = |message: String| Failure::new(FailureReason::Parser, message);
    let parser = &parse.parser;
    for format in &parse.formats {
        let made = record
            .artifacts
            .iter()
            .filter(|a| a.format == *format)
            .count();
        if made != 1 {
            let what = if made == 0 { "no" } else { "more than one" };
            record.failure = Some(short(format!(
                "parser {parser} reported success with {what} {format} artifact"
            )));
            return record;
        }
    }
    if let Some(extra) = record
        .artifacts
        .iter()
        .find(|a| !parse.formats.contains(&a.format))
    {
        record.failure = Some(short(format!(
            "parser {parser} reported an artifact for {}, which was not asked of it",
            extra.format
        )));
    }
    record
}

/// The failure what the task's routes showed ends it with, and why, if they end it (the module's
/// rules).
pub fn ended(snapshot: &TaskSnapshot) -> Option<(Failure, TaskEnd)> {
    let failures = failures(snapshot);
    for (step, failure) in failures.iter().rev() {
        if let Ends::Task(ended) = ends::of(failure).ends {
            return Some((reported(step, failure, failures.len()), ended));
        }
    }
    let mut counts: HashMap<FailureReason, usize> = HashMap::new();
    for (_, failure) in &failures {
        let count = counts.entry(failure.reason).or_default();
        *count += 1;
        if let Ends::After(limit) = ends::of(failure).ends
            && *count >= limit.most
        {
            let failure = Failure {
                message: (limit.says)(*count),
                ..(*failure).clone()
            };
            return Some((failure, limit.ended));
        }
    }
    let used = snapshot.traffic_bytes;
    (super::traffic_left(&snapshot.spec, used) == 0).then(|| {
        let failure = Failure::new(
            FailureReason::UsageLimit,
            format!(
                "the task reached its limit of traffic: {used} bytes sent and received through the exits, of {}",
                snapshot.spec.traffic_limit_bytes
            ),
        );
        (failure, TaskEnd::Traffic)
    })
}

/// The failure a task past its deadline ends with when nothing is pending.
pub fn deadline_after_last_route(snapshot: &TaskSnapshot) -> Option<Failure> {
    // A scrape's parses are set by its win, a parse task's as it was made.
    let pending = !super::pending::unreported(snapshot).is_empty()
        || snapshot.parses.iter().any(|p| p.record.is_none());
    if pending {
        return None;
    }
    let (_, last) = failures(snapshot).pop()?;
    Some(Failure {
        message: format!(
            "the task's deadline passed after its last route ended: {}",
            last.message
        ),
        ..last.clone()
    })
}

/// Where the task stands once a step won it: none without a winner.
pub fn won(snapshot: &TaskSnapshot, now_ms: u64) -> Option<Won> {
    let winner = snapshot.winner?;
    let step = snapshot.attempts.iter().find(|a| a.step_id == winner)?;
    Some(parses_end(snapshot, Some(step), now_ms))
}

/// Where a parse task stands ([`crate::model::TaskTypeSpec::Parse`]), its parses set as it was
/// made: as a won scrape's ([`won`]), but that the formats are its parses' alone and no scraper made
/// them.
pub fn uploaded(snapshot: &TaskSnapshot, now_ms: u64) -> Won {
    parses_end(snapshot, None, now_ms)
}

/// Where a task whose parses are set stands, the one rule of a won scrape and an uploaded file:
/// waiting while a parse has no record; failed with the first parse that failed; else its formats
/// in the order asked, made by `step` (the winning step's record, none for an uploaded file) or its
/// parses, failed when none could be made and some were not.
fn parses_end(snapshot: &TaskSnapshot, step: Option<&StepRecord>, now_ms: u64) -> Won {
    if snapshot.parses.iter().any(|p| p.record.is_none()) {
        return Won::Parsing;
    }
    if let Some(failure) = parse_failure(snapshot) {
        return Won::Done(Box::new(failed(
            &snapshot.spec,
            failure,
            TaskEnd::Parse,
            now_ms,
        )));
    }
    let made: Vec<_> = step
        .into_iter()
        .flat_map(|step| &step.artifacts)
        .chain(
            snapshot
                .parses
                .iter()
                .filter_map(|p| p.record.as_ref())
                .flat_map(|r| &r.artifacts),
        )
        .collect();
    let formats = &snapshot.spec.formats;
    let artifacts: Vec<_> = formats
        .iter()
        .filter_map(|format| made.iter().copied().find(|a| a.format == *format))
        .cloned()
        .collect();
    let not_made: Vec<NotMade> = step
        .into_iter()
        .flat_map(|step| &step.not_made)
        .filter(|n| formats.contains(&n.format))
        .cloned()
        .collect();
    if artifacts.is_empty() && !not_made.is_empty() {
        let whys: Vec<String> = not_made
            .iter()
            .map(|n| format!("{}: {}", n.format, n.why))
            .collect();
        let failure = Failure::new(
            FailureReason::NotMade,
            format!("no format asked could be made: {}", whys.join("; ")),
        );
        return Won::Done(Box::new(failed(
            &snapshot.spec,
            failure,
            TaskEnd::Request,
            now_ms,
        )));
    }
    Won::Done(Box::new(TaskResult::Success {
        task_id: snapshot.spec.id,
        total_ms: now_ms.saturating_sub(snapshot.spec.created_at_ms),
        artifacts,
        scraper: step.map(|step| step.scraper.clone()),
        pages: Vec::new(),
        not_made,
        results: Vec::new(),
        served_from: step.and_then(|step| step.served_from),
    }))
}

/// The failure of the first of the task's parses that failed, said as its parser's.
fn parse_failure(snapshot: &TaskSnapshot) -> Option<Failure> {
    snapshot.parses.iter().find_map(|p| {
        let failure = p.record.as_ref()?.failure.as_ref()?;
        Some(Failure {
            message: format!("parser {}: {}", p.spec.parser, failure.message),
            ..failure.clone()
        })
    })
}

/// The result of task `spec` failed with `failure` at `now_ms`, ended so for why `ended` says.
pub fn failed(spec: &TaskSpec, failure: Failure, ended: TaskEnd, now_ms: u64) -> TaskResult {
    TaskResult::Failed {
        task_id: spec.id,
        total_ms: now_ms.saturating_sub(spec.created_at_ms),
        cause: failure,
        ended,
        results: Vec::new(),
    }
}

/// Every step of the plan that failed, with its failure, in the order the steps were set.
fn failures(snapshot: &TaskSnapshot) -> Vec<(&Step, &Failure)> {
    let Some(plan) = &snapshot.plan else {
        return Vec::new();
    };
    plan.steps
        .iter()
        .filter_map(|step| {
            let reported = snapshot
                .attempts
                .iter()
                .find(|a| a.step_id == step.id)
                .and_then(|a| a.failure.as_ref());
            let given_up = || {
                snapshot
                    .given_up
                    .iter()
                    .find(|g| g.step_id == step.id)
                    .map(|g| &g.failure)
            };
            Some((step, reported.or_else(given_up)?))
        })
        .collect()
}

/// The task's failure when step `step`'s `failure` ends it, `failed` of its steps having failed.
fn reported(step: &Step, failure: &Failure, failed: usize) -> Failure {
    let kind = step.scraper.as_str();
    let message = if failed > 1 {
        format!("{kind}: {} ({failed} steps failed)", failure.message)
    } else {
        format!("{kind}: {}", failure.message)
    };
    Failure {
        message,
        ..failure.clone()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/tasks/decide.rs"]
mod tests;
