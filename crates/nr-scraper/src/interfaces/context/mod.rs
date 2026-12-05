mod traffic;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::actions::Snapshot;
use crate::judge::Judgement;
use nr_shared::model::{
    Action, Delivers, ExitBinding, Format, Loads, PageRequests, ProxyRef, RouteState, ScrapeJob,
    Verdict, WarmKey,
};
use tokio::sync::Notify;
use tokio::time::Instant;

pub use self::traffic::Traffic;
use crate::interfaces::bundle::SessionBundle;

/// Everything an engine needs to fetch one page. A step that is cancelled
/// (its task won by another step, or ended), runs out of time or spends its
/// traffic is stopped by dropping its fetch's future where it stands
/// ([`crate::engine::ScrapeEngine::fetch`]).
#[derive(Debug)]
pub struct FetchContext {
    /// The step, as its scraper claimed it: its route, and whether it
    /// captures a session (`ScrapeJob::capture_session`, as the one that set
    /// it decided: a browser's engine reports it, or why
    /// it could not, in `FetchedPage::session`; only browsers create
    /// sessions, so the light engine reports none and is never asked to).
    pub job: ScrapeJob,
    /// The unpacked session bundle its route carries, to start from: the
    /// engine applies it whole or fails the step.
    pub session: Option<Arc<SessionBundle>>,
    /// When the step was claimed (unix ms, by the process's clock): when
    /// its exit is in use from.
    pub claimed_at_ms: u64,
    /// Files the engine must produce besides the document: those of its
    /// declared outputs the step stores, as requested or for its parses.
    pub files: Vec<Format>,
    /// The step's deadline: the engine stops the step by then.
    pub deadline: Instant,
    /// Where the engine notes what it learns about the step as it goes.
    pub notes: EngineNotes,
    /// Where the engine counts what the step sends and receives through
    /// its exit; the step is stopped once that reaches what it was given.
    pub traffic: Traffic,
}

/// What an engine noted about a step while fetching it, for the step's
/// record. Kept outside the fetch, so a step that fails, is cancelled or
/// runs out of time still reports what was noted before it stopped.
#[derive(Debug, Clone, Default)]
pub struct EngineNotes(Arc<Notes>);

#[derive(Debug, Default)]
struct Notes {
    noted: Mutex<Noted>,
    /// Tells whoever waits that the step's document came.
    document: Notify,
    /// The snapshots the step's captures took, for the step to store.
    snapshots: Mutex<Vec<Snapshot>>,
}

/// What an engine noted about a step ([`EngineNotes`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Noted {
    /// Who the step presented itself as (`StepRecord::identity`).
    pub identity: Option<String>,
    /// The state the step ran in (`StepRecord::state`): carrying its
    /// session once the engine applied it whole (its cookies, and storage
    /// for a browser, where the site sees them); warm once it ran on its
    /// kind's warm state on the origin through its exit, as its warm route
    /// asked (a browser's page parked there, light's connection to it kept
    /// open); else a new visitor.
    pub state: RouteState,
    /// How long the renderer took over the document (`Timings::render_ms`).
    pub render_ms: Option<u64>,
    /// What became of the requests of the page the engine ran
    /// (`StepRecord::requests`; a later page replaces it).
    pub requests: Option<PageRequests>,
    /// The engine's latest judgement of the step's document.
    pub verdict: Option<Verdict>,
    /// The latest of the documents the step's page was seen to show,
    /// counted from the one it was sent to, 1 (0: before its page
    /// committed one; a light step's render first shows the document
    /// fetched, which was judged before it).
    pub document: u32,
    /// A judgement of the document the step's page shows opened it to the
    /// step (`StepRecord::page_opened`,
    /// [`crate::judge::Judgement::opens_page`]): the document the step
    /// ends on, once it ends.
    pub page_opened: bool,
    /// The step's document came: its reply's head (the light engine's
    /// client), its page's commit (a browser's). What tells a step late
    /// (`Step::late_after_ms`).
    pub document_came: bool,
    /// When the page the engine ran committed its document, parsed it and
    /// was ready, and the rule its readiness waited on last
    /// (`Timings::commit_ms` and on).
    pub page: PageTimes,
}

impl EngineNotes {
    /// The step presented itself as `identity` (how its record names it).
    pub fn presented(&self, identity: impl Into<String>) {
        self.lock().identity = Some(identity.into());
    }

    /// The step's session is applied, whole.
    pub fn applied_session(&self) {
        self.lock().state = RouteState::Session;
    }

    /// The step runs on its kind's warm state on the origin, through its
    /// exit.
    pub fn warm(&self) {
        self.lock().state = RouteState::Warm;
    }

    /// The renderer took `took` over the document.
    pub fn rendered(&self, took: Duration) {
        self.lock().render_ms = Some(took.as_millis().min(u128::from(u64::MAX)) as u64);
    }

    /// What became of the page's requests (a later page replaces it).
    pub fn requests(&self, requests: PageRequests) {
        self.lock().requests = Some(requests);
    }

    /// How the page the engine ran went (a later page replaces it).
    pub fn watched(&self, times: PageTimes) {
        self.lock().page = times;
    }

    /// The step's page shows its `document`-th document, counted from the
    /// one it was sent to (1): a document after the first that it was not
    /// seen to show before starts the page's opening again, which its own
    /// judgements then say.
    pub fn shows(&self, document: u32) {
        let mut noted = self.lock();
        if document > noted.document {
            if document > 1 {
                noted.page_opened = false;
            }
            noted.document = document;
        }
    }

    /// A judgement of the document the page shows (`None`: whole); a later
    /// one replaces it, and the page opened once one of that document's
    /// opened it, whatever met the step inside it after.
    pub fn judged(&self, judgement: Option<&Judgement>) {
        let mut noted = self.lock();
        noted.verdict = Some(Judgement::verdict(judgement));
        noted.page_opened |= Judgement::opens_page(judgement);
    }

    /// The step's document came; whoever waits on it is told.
    pub fn document_came(&self) {
        let mut noted = self.lock();
        if noted.document_came {
            return;
        }
        noted.document_came = true;
        drop(noted);
        self.0.document.notify_waiters();
    }

    /// Once the step's document came ([`EngineNotes::document_came`]).
    pub async fn document(&self) {
        let told = self.0.document.notified();
        if self.lock().document_came {
            return;
        }
        told.await;
    }

    /// What was noted so far.
    pub fn noted(&self) -> Noted {
        self.lock().clone()
    }

    /// The step's captures took `snapshots`, its actions done, in the
    /// order taken.
    pub fn took(&self, snapshots: Vec<Snapshot>) {
        *self.0.snapshots.lock().expect("snapshots lock") = snapshots;
    }

    /// The snapshots the step's captures took, handed over to be stored.
    pub fn snapshots(&self) -> Vec<Snapshot> {
        std::mem::take(&mut *self.0.snapshots.lock().expect("snapshots lock"))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Noted> {
        self.0.noted.lock().expect("noted lock")
    }
}

impl FetchContext {
    /// The address the step fetches.
    pub fn url(&self) -> &str {
        &self.job.url
    }

    /// The proxy seed assigned to this step (including the `local` seed).
    pub fn proxy(&self) -> Option<&ProxyRef> {
        self.job.proxy.as_ref()
    }

    /// The proxy server to connect through; `None` = connect directly
    /// (no seed, or the `local` seed).
    pub fn proxy_url(&self) -> Option<&str> {
        self.job.proxy.as_ref().and_then(|p| p.url.as_deref())
    }

    /// The step's actions: its request's own, or the site actions the
    /// planner gave its task.
    pub fn actions(&self) -> &[Action] {
        &self.job.actions
    }

    /// The site actions (their id) the step's actions are, which the
    /// planner gave its task; none: its request's own.
    pub fn site_actions(&self) -> Option<&str> {
        self.job.site_actions.as_deref()
    }

    /// The country the step is for (its ISO code): its task's, the market
    /// its request asked for (`ScrapeJob::country`), never its exit's.
    /// What an action program's `{country}` is.
    pub fn country(&self) -> &str {
        &self.job.country
    }

    /// The warm state the step leaves where its engine keeps it: its origin
    /// through its exit, in use since the step was claimed.
    pub fn warm_key(&self) -> WarmKey {
        WarmKey {
            origin: self.job.site.origin.clone(),
            exit: self.job.proxy.clone().map(|proxy| ExitBinding {
                proxy,
                bound_at_ms: self.claimed_at_ms,
            }),
        }
    }

    /// What the step delivers.
    pub fn delivers(&self) -> Delivers {
        self.job.delivers
    }

    /// How much the step's page loads.
    pub fn loads(&self) -> Loads {
        self.job.loads
    }

    /// Whether a solver unit that asks an outside solving service may act
    /// on the step's page (`ScrapeJob::may_ask_outside`): a background
    /// job's, when the one that set it says so; never a task's step.
    pub fn may_ask_outside(&self) -> bool {
        self.job.may_ask_outside
    }

    /// Whether the engine must produce `format` besides the document.
    pub fn wants_file(&self, format: &Format) -> bool {
        self.files.contains(format)
    }

    /// Time left before the step deadline.
    pub fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }
}

/// When things happened to the page, from a moment the engine names (the
/// start of its fetch).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageTimes {
    /// Its (last) document's commit.
    pub committed: Option<Duration>,
    /// Its (last) document's `DOMContentLoaded`.
    pub dom_content_loaded: Option<Duration>,
    /// When it was last found ready (at rest, or its time up).
    pub ready: Option<Duration>,
    /// The rule of a live page that held its readiness last.
    pub ready_held_by: Option<String>,
}

#[cfg(test)]
#[path = "../../../tests/unit/interfaces/context/mod.rs"]
mod tests;
