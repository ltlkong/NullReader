use std::time::Duration;

use nr_shared::mask::without_proxy_address;
use nr_shared::model::{
    Answer, Artifact, Delivers, Failure, FailureReason, NotMade, ProxyKind, RouteState, ScrapeJob,
    ScraperKind, SessionRef, StepRecord, StoredDocument, Timings, Verdict, WaitedOn,
};

use crate::judge::outcome::{self, Attempt, NetError};

use crate::engine::Release;
use crate::interfaces::{EngineNotes, Traffic};

/// Where a step was when it stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Phase {
    #[default]
    Starting,
    /// The engine is fetching: the document, and for a browser the page getting ready after its
    /// document arrived.
    Fetching,
    Downloading,
    Finishing,
}

/// What is known about a step so far.
#[derive(Debug, Default)]
pub(crate) struct Draft {
    /// When the step was claimed (unix ms).
    pub claimed_at_ms: u64,
    pub phase: Phase,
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

    /// The step's deadline passed: what it was waiting on, and whose wait that was.
    pub(crate) fn deadline_failure(&self, job: &ScrapeJob, by: &Runner) -> Failure {
        let noted = self.notes.noted();
        let reached = "step deadline reached";
        match self.phase {
            Phase::Starting => Failure::new(
                FailureReason::Timeout,
                format!("{reached} before the fetch began"),
            )
            .waiting_on(WaitedOn::Step {
                scraper: by.scraper.clone(),
            }),
            // The document arrived and the page was getting ready: the page's own work, not the way
            // to it.
            Phase::Fetching if noted.page.committed.is_some() => Failure::new(
                FailureReason::Timeout,
                match &noted.page.ready_held_by {
                    Some(rule) => {
                        format!("{reached} while the page was getting ready (waiting on {rule})")
                    }
                    None => format!("{reached} while the page was getting ready"),
                },
            )
            .waiting_on(WaitedOn::Site),
            Phase::Fetching => outcome::network(
                NetError::Timeout,
                &format!("{reached} while fetching the page"),
                self.attempt(job),
            )
            .waiting_on(WaitedOn::Site),
            Phase::Downloading => outcome::network(
                NetError::Timeout,
                &format!("{reached} while downloading the page"),
                self.attempt(job),
            )
            .waiting_on(WaitedOn::Site),
            Phase::Finishing => Failure::new(
                FailureReason::Timeout,
                format!("{reached} while waiting on the worker storing its outputs"),
            )
            .waiting_on(WaitedOn::Storage),
        }
    }

    /// The step's record, run by `by` ([`StepRecord::instance`]) after it claimed the step at
    /// `claimed_at_ms` and took `total`.
    pub(crate) fn into_record(
        self,
        job: &ScrapeJob,
        by: &Runner,
        claimed_at_ms: u64,
        failure: Option<Failure>,
        total: Duration,
    ) -> StepRecord {
        let ok = failure.is_none();
        let noted = self.notes.noted();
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
            sticky_session: job
                .proxy
                .as_ref()
                .is_some_and(|p| p.kind == ProxyKind::Rotating && p.url.is_some()),
            state: noted.state,
            identity: noted.identity,
            http_status: self.http_status,
            // The judgement of the document handed over; an engine that stopped on its own
            // judgement noted it.
            verdict: self.verdict.or(noted.verdict),
            page_opened: noted.page_opened,
            answer: if ok { self.answer } else { None },
            failure,
            timings: Timings {
                render_ms: noted.render_ms,
                commit_ms: noted.page.committed.map(millis),
                dom_content_loaded_ms: noted.page.dom_content_loaded.map(millis),
                ready_ms: noted.page.ready.map(millis),
                ready_held_by: noted.page.ready_held_by,
                total_ms: millis(total),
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
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/steps/draft.rs"]
mod tests;
