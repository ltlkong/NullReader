use std::time::Duration;

use nr_shared::mask::without_proxy_address;
use nr_shared::tasks::ends::{self, Learns};
use nr_shared::model::{
    Answer, Artifact, Delivers, Failure, FailureReason, NotMade, RouteState, ScrapeJob,
    ScraperKind, SessionRef, StepRecord, StoredDocument, Timings, Verdict, WaitedOn,
};
use tokio::time::Instant;

use crate::judge::outcome::{self, Attempt, NetError};

use crate::engine::Release;
use crate::interfaces::{EngineNotes, Noted, Phase, Traffic};

/// What is known about a step so far.
#[derive(Debug, Default)]
pub(crate) struct Draft {
    /// When the step was claimed (unix ms).
    pub claimed_at_ms: u64,
    pub http_status: Option<u16>,
    /// URL after redirects, once the response arrived.
    pub final_url: Option<String>,
    /// The phases measured so far; `total_ms` is the runner's.
    pub timings: Timings,
    /// The judgement of the document the engine handed over.
    pub verdict: Option<Verdict>,
    pub bytes: u64,
    pub artifacts: Vec<Artifact>,
    /// The file the step stored for its parses ([`StepRecord::document`]).
    pub document: Option<StoredDocument>,
    /// The formats asked that cannot be made of what came ([`StepRecord::not_made`]).
    pub not_made: Vec<NotMade>,
    pub session_captured: Option<SessionRef>,
    /// Why the session the step was to capture was not captured.
    pub capture_failure: Option<Failure>,
    /// What the judge's outcome made of the reply that did not fail the step
    /// ([`StepRecord::answer`]).
    pub answer: Option<Answer>,
    /// What the engine notes while it fetches (`FetchContext::notes`).
    pub notes: EngineNotes,
    /// What the step sent and received through its exit.
    pub traffic: Traffic,
    /// The engine's completion hook, told the final result once known.
    pub release: Option<Release>,
}

/// Where a step stood, as `noted` says, run by `by`: its own scraper before its fetch began or while
/// it waited for room in it; its exit while its proxy opened the way to the site before the
/// document came ([`Noted::at_exit`]); the site while the page was fetched, read or got ready; the
/// worker as it stored the step's outputs.
pub(crate) fn stood(noted: &Noted, by: &Runner) -> WaitedOn {
    match noted.phase {
        Phase::Starting => WaitedOn::Step {
            scraper: by.scraper.clone(),
        },
        Phase::Fetching if noted.waiting_for_room => WaitedOn::Step {
            scraper: by.scraper.clone(),
        },
        Phase::Fetching if noted.at_exit() => WaitedOn::Exit,
        Phase::Fetching | Phase::Downloading => WaitedOn::Site,
        Phase::Finishing => WaitedOn::Storage,
    }
}

pub(crate) fn millis(d: Duration) -> u64 {
    d.as_millis().min(u128::from(u64::MAX)) as u64
}

/// Who runs the steps: the scraper kind and instance (its registry id).
#[derive(Debug, Clone)]
pub(crate) struct Runner {
    pub scraper: ScraperKind,
    pub instance: String,
}

impl Draft {
    pub(crate) fn attempt(&self, job: &ScrapeJob) -> Attempt {
        Attempt {
            used_proxy: job.proxy.as_ref().is_some_and(|p| p.url.is_some()),
            exit_seed: job.proxy.is_some(),
            used_session: self.notes.noted().state == RouteState::Session,
            session_proven: job.route.session().is_some_and(|s| s.proven),
            for_page: job.delivers == Delivers::Page,
        }
    }

    /// The step's deadline passed, the step standing as `noted` says (read as the deadline came):
    /// what it was waiting on ([`stood`]), and whose wait that was.
    pub(crate) fn deadline_failure(&self, job: &ScrapeJob, by: &Runner, noted: &Noted) -> Failure {
        let reached = "step deadline reached";
        let on = stood(noted, by);
        let failure = match (noted.phase, &on) {
            (Phase::Starting, _) => Failure::new(
                FailureReason::Timeout,
                format!("{reached} before the fetch began"),
            ),
            // Its time went waiting for room in its own scraper, on either engine: the scraper's
            // own load, no fault of the site or the exit.
            (_, WaitedOn::Step { .. }) => Failure::new(
                FailureReason::Timeout,
                format!(
                    "{reached} while waiting for room in its scraper ({})",
                    by.scraper
                ),
            ),
            // Its exit's proxy held the way to the site: the exit's wait.
            (_, WaitedOn::Exit) => outcome::network(
                NetError::Timeout,
                &format!("{reached} while its exit's proxy had not yet opened the way to the site"),
                self.attempt(job),
            ),
            // The document arrived and the page was getting ready: the page's own work, not the way
            // to it. Said as the page's watch says a page not ready: the rule that held it and the
            // requests still open.
            (Phase::Fetching, _) if noted.page.committed.is_some() => {
                let held = match &noted.page.ready_held_by {
                    Some(rule) => format!(": rule `{rule}` still held"),
                    None => String::new(),
                };
                let open = match &noted.page.open {
                    Some(open) => format!("; {open}"),
                    None => String::new(),
                };
                Failure::new(
                    FailureReason::Timeout,
                    format!("{reached} while the page was getting ready{held}{open}"),
                )
            }
            (Phase::Fetching, _) => outcome::network(
                NetError::Timeout,
                &format!("{reached} while fetching the page"),
                self.attempt(job),
            ),
            (Phase::Downloading, _) => outcome::network(
                NetError::Timeout,
                &format!("{reached} while downloading the page"),
                self.attempt(job),
            ),
            (Phase::Finishing, _) => Failure::new(
                FailureReason::Timeout,
                format!("{reached} while waiting on the worker storing its outputs"),
            ),
        };
        failure.waiting_on(on)
    }

    /// The step's record, run by `by` ([`StepRecord::instance`]) after it claimed the step at
    /// `claimed_at_ms` and began it at `began`, its times from then.
    pub(crate) fn into_record(
        self,
        job: &ScrapeJob,
        by: &Runner,
        claimed_at_ms: u64,
        failure: Option<Failure>,
        began: Instant,
    ) -> StepRecord {
        let ok = failure.is_none();
        let noted = self.notes.noted();
        // The page a step was stopped on before it was handed over, as the judge's outcome reads
        // its last judgement, the one reading of a judged page's refusal (2026-12-08: logic fix).
        // A page handed over was read by the outcome itself.
        let stopped_on = failure
            .as_ref()
            .filter(|f| ends::of(f).learns == Learns::Stopped && self.verdict.is_none())
            .and_then(|_| noted.judgement())
            .and_then(|judgement| outcome::judged_reason(judgement, self.attempt(job)));
        // The judgement of the document handed over; an engine that stopped on its own judgement
        // noted it.
        let verdict = self.verdict.or_else(|| noted.verdict());
        // Kept with the task and shown: the message may quote the proxy.
        let failure = failure.map(|mut f| {
            if let Some(url) = job.proxy.as_ref().and_then(|p| p.url.as_deref()) {
                f.message = without_proxy_address(&f.message, url);
            }
            f
        });
        StepRecord {
            task_id: job.task_id,
            step_id: job.step_id,
            scraper: by.scraper.clone(),
            instance: by.instance.clone(),
            claimed_at_ms,
            url: self.final_url.clone().unwrap_or_else(|| job.url.clone()),
            site: job.site.clone(),
            proxy_id: job.proxy.as_ref().map(|p| p.id.clone()),
            site_token: job
                .proxy
                .as_ref()
                .and_then(|p| p.token.as_ref())
                .map(|t| t.token.clone()),
            state: noted.state,
            identity: noted.identity,
            http_status: self.http_status,
            verdict,
            page_opened: noted.page_opened,
            passed_check: noted.passed_check,
            stopped_on,
            answer: if ok { self.answer } else { None },
            failure,
            late: noted.late,
            timings: Timings {
                render_ms: noted.render_ms,
                commit_ms: noted.page.committed.map(millis),
                dom_content_loaded_ms: noted.page.dom_content_loaded.map(millis),
                document_ms: noted
                    .document_parsed
                    .map(|at| millis(at.saturating_duration_since(began))),
                ready_ms: noted.page.ready.map(millis),
                ready_held_by: noted.page.ready_held_by,
                total_ms: millis(began.elapsed()),
                ..self.timings
            },
            bytes: self.bytes,
            traffic_bytes: self.traffic.bytes(),
            // Partial outputs of a failed step are never the task's result.
            artifacts: if ok { self.artifacts } else { Vec::new() },
            document: if ok { self.document } else { None },
            not_made: if ok { self.not_made } else { Vec::new() },
            session_captured: self.session_captured,
            capture_failure: self.capture_failure,
            requests: noted.requests,
            loops: noted.loops,
            notes: noted.notes,
            served_from: None,
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/steps/draft.rs"]
mod tests;
