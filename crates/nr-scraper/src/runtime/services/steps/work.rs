//! The work of a picked step.

use std::sync::Arc;

use crate::content::{CONTENT, Kind};
use crate::judge::outcome::{Answer, Replied};
use crate::judge::{DocumentKind, Judged, Judgement, Reply};
use async_trait::async_trait;
use nr_shared::model::{
    ContentKind, Delivers, Failure, FailureReason, ScrapeJob, ScraperKind, WaitedOn,
};
use nr_shared::storage::WorkerClient;
use nr_shared::tasks::{StepStart, ends};
use nr_shared::time::Clock;
use tokio::time::Instant;

use super::StepWork;
use super::draft::{Draft, millis};
use crate::engine::{Equipment, FetchedPage, ScrapeEngine, whole};
use crate::interfaces::FetchContext;
use crate::interfaces::Phase;
use crate::interfaces::bundle::SessionBundle;
use crate::interfaces::bundle::SessionCapture;
use crate::runtime::services::bundles::{self, BundleCache};
use crate::runtime::services::document::{DocumentService, WholeDocument};
use crate::runtime::services::templates::TemplateFiler;

/// What a picked step does, from loading its session to its outputs.
pub(crate) struct Fetch {
    pub engine: Arc<dyn ScrapeEngine>,
    pub scraper: ScraperKind,
    /// The kinds of reply its engine takes (those it declares): one of any other is no page to it.
    pub kinds: Vec<ContentKind>,
    /// What the engine judges, acts and keeps by, given with every step.
    pub equipment: Equipment,
    pub documents: DocumentService,
    pub worker: WorkerClient,
    /// The session bundles loaded so far.
    pub sessions: BundleCache,
    /// What files the pages delivered among their sites' templates.
    pub templates: Arc<TemplateFiler>,
    /// What a captured session's time is read by.
    pub clock: Clock,
}

#[async_trait]
impl StepWork for Fetch {
    async fn run(
        &self,
        job: &ScrapeJob,
        start: &StepStart,
        draft: &mut Draft,
        deadline: Instant,
    ) -> Result<(), Failure> {
        let done = self.fetch(job, start, draft, deadline).await;
        // The session the step carried is dead (turned away, unusable, or its page met a check
        // first).
        if let Some(session) = job.route.session()
            && ends::session_dies(
                done.as_ref().err(),
                draft.notes.noted().passed_check.as_ref(),
            )
        {
            self.sessions.forget(&session.storage_key).await;
        }
        done
    }
}

impl Fetch {
    async fn fetch(
        &self,
        job: &ScrapeJob,
        start: &StepStart,
        draft: &mut Draft,
        deadline: Instant,
    ) -> Result<(), Failure> {
        // Only a step that delivers the page produces outputs.
        let work = match job.delivers {
            Delivers::Page => Some(DocumentService::assign(job, start)?),
            Delivers::Session | Delivers::Reply => None,
        };
        let session = self.load_session(job).await?;
        let files = work
            .iter()
            .flat_map(|work| work.own.iter().cloned())
            .filter(|f| *f != CONTENT.format)
            .collect();
        let ctx = FetchContext {
            job: job.clone(),
            session,
            claimed_at_ms: draft.claimed_at_ms,
            clock: self.clock,
            files,
            deadline,
            notes: draft.notes.clone(),
            traffic: draft.traffic.clone(),
        };

        draft.notes.enter(Phase::Fetching);
        let fetch_started = Instant::now();
        let page = self
            .engine
            .fetch(&ctx, &self.equipment)
            .await
            .map_err(|e| e.failure(draft.attempt(job)))?;
        let FetchedPage {
            status,
            headers,
            final_url,
            content,
            charset,
            mut body,
            headers_at,
            judged,
            files,
            session: state,
            release,
            unshown,
            sheets,
        } = page;
        draft.release = release;
        // Why a session was not captured is the step's failure, as any of its engine's.
        let state = state.map(|captured| captured.map_err(|e| e.failure(draft.attempt(job))));
        draft.final_url = Some(final_url.clone());
        draft.timings.ttfb_ms = Some(millis(headers_at.saturating_duration_since(fetch_started)));
        draft.http_status = Some(status);

        // Nothing is stored or parsed before the response is judged.
        draft.notes.enter(Phase::Downloading);
        let Judged { held } = if let Some(judged) = judged {
            judged
        } else {
            let reply = Reply {
                status,
                headers: &headers,
                asked_url: &job.url,
                final_url: &final_url,
            };
            let document = (content.kind == Kind::Html && !unshown).then_some(DocumentKind::Sent);
            self.equipment
                .judge
                .hold(reply, document, &mut body)
                .await
                .map_err(|e| e.failure(draft.attempt(job)))?
        };
        draft.timings.hold_ms = Some(millis(headers_at.elapsed()));
        draft.verdict = Some(Judgement::verdict(held.judgement.as_ref()));
        let answer = self.equipment.judge.outcome(
            Replied {
                status,
                headers: &headers,
                judgement: held.judgement.as_ref(),
                blank: held.is_blank(),
                // What its tool did not show (a download) is named by the type it came as.
                unshown: if unshown {
                    Some(content.content_type.as_str())
                } else {
                    (!self.kinds.contains(&content.kind.declared())).then_some(content.kind.name())
                },
            },
            draft.attempt(job),
        )?;
        draft.answer = Some(answer);

        match job.delivers {
            Delivers::Reply => {
                draft.bytes = held.bytes() as u64;
                draft.timings.fetch_ms = Some(millis(fetch_started.elapsed()));
                Ok(())
            }
            Delivers::Session => {
                draft.bytes = held.bytes() as u64;
                draft.timings.fetch_ms = Some(millis(fetch_started.elapsed()));
                draft.notes.enter(Phase::Finishing);
                // The step is there for the session: without it, it failed.
                self.capture(job, state, draft).await
            }
            Delivers::Page => {
                let work = work.expect("a step that delivers the page has its work assigned");
                // Judged, the document is read whole, then handed to its consumers.
                let document = whole(held, body).await;
                draft.timings.fetch_ms = Some(millis(fetch_started.elapsed()));
                let document = document.map_err(|e| e.failure(draft.attempt(job)))?;
                draft.bytes = document.len() as u64;
                draft.notes.enter(Phase::Finishing);
                // The site's own page, as HTML, is filed once delivered.
                let filed = (answer == Answer::Page && content.kind == Kind::Html)
                    .then(|| document.clone());
                let snapshots = draft.notes.snapshots();
                let delivered = self
                    .documents
                    .deliver(
                        job,
                        &work,
                        WholeDocument {
                            bytes: document,
                            content: &content,
                            charset: charset.as_deref(),
                        },
                        files,
                        snapshots,
                        sheets,
                        draft,
                    )
                    .await?;
                draft.artifacts = delivered.artifacts;
                draft.document = delivered.document;
                draft.not_made = delivered.not_made;
                if let Some(document) = filed {
                    self.templates.file(
                        job.site.origin.clone(),
                        job.url.clone(),
                        document,
                        charset.clone(),
                    );
                }
                // The site's answer that there is no such page says nothing of a session: none is
                // kept from it.
                if job.capture_session && answer == Answer::Page {
                    // The page itself is done; a failed capture only costs the pool a session, not
                    // the user their result.
                    if let Err(failure) = self.capture(job, state, draft).await {
                        tracing::warn!(task_id = %job.task_id, step_id = job.step_id, reason = failure.reason.as_str(), message = %failure.message, "session not captured");
                        draft.capture_failure = Some(failure);
                    }
                }
                Ok(())
            }
        }
    }
}

impl Fetch {
    /// Load the session the plan assigned.
    async fn load_session(&self, job: &ScrapeJob) -> Result<Option<Arc<SessionBundle>>, Failure> {
        let Some(reference) = job.route.session() else {
            return Ok(None);
        };
        bundles::load_cached(&self.sessions, &self.worker, reference)
            .await
            .map(Some)
            .map_err(|err| err.failure(reference))
    }

    /// Store the bundle of the session the engine captured (`state`), kept as long as the step says
    /// ([`keep`]), noting it (or what it lacks) on the step's record, from where it joins the
    /// session pool if the step's success is kept.
    async fn capture(
        &self,
        job: &ScrapeJob,
        state: Option<Result<SessionCapture, Failure>>,
        draft: &mut Draft,
    ) -> Result<(), Failure> {
        let captured = state.unwrap_or_else(|| {
            Err(Failure::internal(
                "the engine captured no session for a step that asked for one",
            ))
        })?;
        if let Some(failure) = nothing_to_keep(&captured) {
            return Err(failure);
        }
        let bundle = SessionBundle::new(&job.site.origin, self.clock.now_ms(), captured);
        let stored = bundles::store(&self.worker, &self.scraper, keep_ms(job), bundle)
            .await
            .map_err(|e| {
                Failure::new(FailureReason::Storage, format!("session capture: {e}"))
                    .waiting_on(WaitedOn::Storage)
            })?;
        draft.session_captured = Some(stored);
        Ok(())
    }
}

/// How long (ms) the session a step captures is kept.
fn keep_ms(job: &ScrapeJob) -> u64 {
    job.session_keep_ms.unwrap_or(bundles::SESSION_KEEP_MS)
}

/// A captured session with neither cookies nor storage is none: the site set nothing to come back
/// with.
fn nothing_to_keep(captured: &SessionCapture) -> Option<Failure> {
    (captured.state.cookies.is_empty() && captured.state.local_storage.is_empty()).then(|| {
        Failure::new(
            FailureReason::EmptyBody,
            "nothing to keep: the site set no cookie and no storage",
        )
    })
}

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/steps/work.rs"]
mod tests;
