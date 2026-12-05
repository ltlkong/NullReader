//! A task's detail ([`nr_shared::api::TaskDetail`]) built from a [`TaskRecord`].

use nr_shared::api::{
    ExitView, FailureView, GivenUpStepView, Outcome, PageView, ParserCallView, PendingState,
    PendingStepView, PlanView, PlannedStepView, ProducedArtifact, ProducerKind, ProducerView,
    RequestView, StepExitView, StepView, TaskDetail, TimingsView, VerdictView,
};
use nr_shared::mask::mask_text;
use nr_shared::model::{
    ParseRecord, Plan, ProxyRef, Step, StepRecord, TaskResult, Timings, Verdict,
};
use nr_shared::pool::ItemState;

use crate::services::tasks::TaskRecord;

pub(crate) fn detail(record: TaskRecord) -> TaskDetail {
    let TaskRecord {
        source,
        status,
        spec,
        plan,
        attempts,
        given_up,
        parses,
        result,
        finished_at_ms,
        in_pool,
    } = record;
    let steps = attempts
        .iter()
        .map(|o| step_view(o, plan.as_ref(), &parses))
        .collect();
    let given_up = given_up
        .into_iter()
        .map(|g| {
            let planned = plan.as_ref().and_then(|p| p.step(g.step_id));
            GivenUpStepView {
                step_id: g.step_id,
                scraper: planned.map(|step| step.scraper.clone()),
                failure: FailureView::from(g.failure),
            }
        })
        .collect();
    let in_progress = in_pool
        .iter()
        .filter_map(|(id, state)| {
            let step = plan.as_ref()?.step(*id)?;
            let (state, error) = match state {
                Ok(ItemState::Open) => (PendingState::Waiting, None),
                Ok(ItemState::Claimed) => (PendingState::Claimed, None),
                Ok(ItemState::Absent) => (PendingState::Reporting, None),
                Err(why) => (PendingState::Unknown, Some(why.clone())),
            };
            Some(PendingStepView {
                step_id: *id,
                scraper: step.scraper.clone(),
                state,
                error,
            })
        })
        .collect();
    let total_ms = result.as_ref().map(TaskResult::total_ms);
    let (artifacts, pages, not_made, error, ended) = match result {
        Some(TaskResult::Success {
            artifacts,
            pages,
            not_made,
            ..
        }) => {
            let artifacts = artifacts
                .into_iter()
                .map(|a| ProducedArtifact {
                    producer: producer(&a.storage_key, &attempts, &parses),
                    format: a.format,
                    storage_key: a.storage_key,
                    size: a.size,
                    content_type: a.content_type,
                })
                .collect();
            let pages = pages.into_iter().map(PageView::from).collect();
            (artifacts, pages, not_made, None, None)
        }
        Some(TaskResult::Failed { cause, ended, .. }) => (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Some(FailureView::from(cause)),
            Some(ended),
        ),
        None => (Vec::new(), Vec::new(), Vec::new(), None, None),
    };
    TaskDetail {
        task_id: spec.id,
        status,
        source,
        created_at_ms: spec.created_at_ms,
        finished_at_ms,
        total_ms,
        plan: plan.as_ref().map(plan_view),
        steps,
        given_up,
        in_progress,
        artifacts,
        pages,
        not_made,
        error,
        ended,
        request: RequestView {
            type_spec: spec.type_spec,
            parent: spec.parent,
            url: mask_text(&spec.url),
            original_url: mask_text(&spec.original_url),
            sync: spec.reply_to.is_some(),
            formats: spec.formats,
            country: spec.country,
            actions: spec
                .actions
                .iter()
                .map(nr_shared::model::Action::describe)
                .collect(),
            selectors: spec.selectors,
        },
    }
}

fn plan_view(plan: &Plan) -> PlanView {
    PlanView {
        planned_at_ms: (plan.planned_at_ms > 0).then_some(plan.planned_at_ms),
        origin: plan.site.origin.clone(),
        template: plan.site.template.clone(),
        steps: plan.steps.iter().map(planned_step).collect(),
        notes: plan.notes.clone(),
    }
}

fn planned_step(step: &Step) -> PlannedStepView {
    PlannedStepView {
        step_id: step.id,
        scraper: step.scraper.clone(),
        class: step.class,
        proxy: step.proxy.as_ref().map(exit),
        route: step.route.state(),
        capture_session: step.capture_session,
        offered_at_ms: step.offered_at_ms,
        timeout_ms: step.timeout_ms,
    }
}

/// Only the seed's facts: its `url` (address and credentials) stays out.
fn exit(proxy: &ProxyRef) -> ExitView {
    ExitView {
        seed: proxy.id.clone(),
        kind: proxy.kind,
        group: proxy.group.clone(),
        market: proxy.market.clone(),
        place: proxy.place.clone(),
        exit_ip: proxy.exit_ip.clone(),
    }
}

/// The step as its scraper reported it, with the parses of its document that have a record.
fn step_view(o: &StepRecord, plan: Option<&Plan>, parses: &[ParseRecord]) -> StepView {
    let planned = plan.and_then(|p| p.step(o.step_id));
    let offered_at = planned.map(|step| step.offered_at_ms);
    let claimed_at = (o.claimed_at_ms > 0).then_some(o.claimed_at_ms);
    let proxy = planned
        .and_then(|step| step.proxy.as_ref())
        .map(|p| StepExitView {
            seed: exit(p),
            sticky_session: o.sticky_session,
        });
    StepView {
        step_id: o.step_id,
        scraper: o.scraper.clone(),
        instance: (!o.instance.is_empty()).then(|| o.instance.clone()),
        outcome: if o.ok() {
            Outcome::Succeeded
        } else if o.canceled() {
            Outcome::Canceled
        } else {
            Outcome::Failed
        },
        claimed_at_ms: claimed_at,
        finished_at_ms: claimed_at.map(|at| at + o.timings.total_ms),
        timings: timings(
            &o.timings,
            offered_at.zip(claimed_at).map(|(o, c)| c.saturating_sub(o)),
        ),
        proxy,
        route: o.state,
        session_captured: o.session_captured.is_some(),
        capture_failure: o.capture_failure.clone().map(FailureView::from),
        identity: o.identity.clone(),
        url: mask_text(&o.url),
        http_status: o.http_status,
        bytes: o.bytes,
        requests: o.requests,
        verdict: o.verdict.as_ref().map(verdict),
        failure: o.failure.clone().map(FailureView::from),
        parsers: parses
            .iter()
            .filter(|p| p.step_id == o.step_id)
            .map(parse_view)
            .collect(),
    }
}

fn timings(t: &Timings, pool_wait_ms: Option<u64>) -> TimingsView {
    TimingsView {
        pool_wait_ms,
        ttfb_ms: t.ttfb_ms,
        hold_ms: t.hold_ms,
        render_ms: t.render_ms,
        commit_ms: t.commit_ms,
        dom_content_loaded_ms: t.dom_content_loaded_ms,
        ready_ms: t.ready_ms,
        ready_held_by: t.ready_held_by.clone(),
        fetch_ms: t.fetch_ms,
        store_ms: t.store_ms,
        total_ms: t.total_ms,
    }
}

fn verdict(v: &Verdict) -> VerdictView {
    VerdictView {
        page: v.means,
        rule: v.rule.clone(),
        vendor: v.vendor.clone(),
        check: v.check.clone(),
    }
}

/// A parse as its record has it: the formats it made are those of its artifacts.
fn parse_view(p: &ParseRecord) -> ParserCallView {
    ParserCallView {
        parser: p.parser.clone(),
        instance: p.instance.clone(),
        formats: p.artifacts.iter().map(|a| a.format.clone()).collect(),
        duration_ms: p.duration_ms,
        failure: p.failure.clone().map(FailureView::from),
    }
}

/// Who stored the result under `key`.
fn producer(key: &str, steps: &[StepRecord], parses: &[ParseRecord]) -> Option<ProducerView> {
    if let Some(parse) = parses
        .iter()
        .find(|p| p.artifacts.iter().any(|a| a.storage_key == key))
    {
        return Some(ProducerView {
            kind: ProducerKind::Parser,
            name: parse.parser.clone(),
            instance: parse.instance.clone(),
            step_id: parse.step_id,
        });
    }
    steps
        .iter()
        .find(|o| o.artifacts.iter().any(|a| a.storage_key == key))
        .map(|step| ProducerView {
            kind: ProducerKind::Scraper,
            name: step.scraper.as_str().to_string(),
            instance: (!step.instance.is_empty()).then(|| step.instance.clone()),
            step_id: step.step_id,
        })
}

#[cfg(test)]
#[path = "../../../tests/unit/services/tasks/view.rs"]
mod tests;
