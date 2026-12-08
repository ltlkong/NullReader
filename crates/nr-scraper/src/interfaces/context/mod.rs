mod traffic;
mod way;

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::actions::Snapshot;
use crate::judge::Judgement;
use nr_shared::model::{
    Action, CheckId, Country, Delivers, Format, Loads, LoopRun, PageRequests, ProxyRef, RouteState,
    ScrapeJob, Verdict, WaitedOn, WarmKey,
};
use nr_shared::time::Clock;
use tokio::sync::Notify;
use tokio::time::Instant;

pub use self::traffic::Traffic;
pub use self::way::WayLayer;
pub(crate) use self::way::WayOpening;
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
    /// The process's clock, the one the step reads the time by.
    pub clock: Clock,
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
    /// Tells whoever waits that the step reached a stage ([`EngineNotes::reached`]).
    told: Notify,
    /// The snapshots the step's captures took, for the step to store.
    snapshots: Mutex<Vec<Snapshot>>,
}

/// Where a step was when it stopped, or went late: its runner's phase.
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
    /// The engine's latest judgement of the step's document: none before
    /// one was judged, and judged whole when it holds none
    /// ([`Noted::verdict`], [`Noted::judgement`]).
    judged: Option<Option<Judgement>>,
    /// The latest of the documents the step's page was seen to show,
    /// counted from the one it was sent to, 1 (0: before its page
    /// committed one; a light step's render first shows the document
    /// fetched, its first, which was judged before it).
    pub document: u32,
    /// A judgement of the document the step's page shows opened it to the
    /// step (`StepRecord::page_opened`,
    /// [`crate::judge::Judgement::opens_page`]): the document the step
    /// ends on, once it ends.
    pub page_opened: bool,
    /// The latest check a judgement of the step's page found, with the
    /// document it was found in.
    pub checked: Option<(u32, CheckId)>,
    /// A check a document of the step showed before a later document of it
    /// opened as its page (`StepRecord::passed_check`): the visitor got
    /// past it. A check found in the document the page opened in, before or
    /// after it opened, is none.
    pub passed_check: Option<CheckId>,
    /// The step's document came: its reply's head (the light engine's
    /// client), its page's commit (a browser's). Past it, the step no
    /// longer stands at its exit ([`Noted::at_exit`]).
    pub document_came: bool,
    /// When the step's document came whole and was parsed
    /// ([`EngineNotes::document_parsed`]): what tells a step late
    /// (`Step::late_after_ms`) and its time to its document
    /// (`Timings::document_ms`).
    pub document_parsed: Option<Instant>,
    /// When the page the engine ran committed its document, parsed it and
    /// was ready, and the rule its readiness waited on last
    /// (`Timings::commit_ms` and on).
    pub page: PageTimes,
    /// How each `loop` of the step's actions went, once they were done
    /// (`StepRecord::loops`).
    pub loops: Vec<LoopRun>,
    /// The step waits for room in its own scraper ([`EngineNotes::room`]): a
    /// step whose deadline comes meanwhile waited on its scraper, not on
    /// its site, whichever engine it runs on.
    pub waiting_for_room: bool,
    /// The ways through the step's exit being opened now: its proxy's tunnels to the site not yet
    /// answered ([`EngineNotes::opening_way`]).
    pub opening_ways: usize,
    /// A way through the step's exit was asked for: what its bound at its exit counts from
    /// (`Step::exit_late_after_ms`). None for a step that opens none: directly, or on connections
    /// kept open.
    pub way_asked: bool,
    /// A way through the step's exit opened ([`WayOpening::opened`]): its bound at its exit no
    /// longer holds.
    pub way_opened: bool,
    /// Where the step stood when it went late (`StepRecord::late`), as its runner found it.
    pub late: Option<WaitedOn>,
    /// The runner's phase of the step.
    pub(crate) phase: Phase,
    /// What the engine noted of the step for whoever reads its task
    /// (`StepRecord::notes`): a style sheet of its page left out, and why.
    pub notes: Vec<String>,
}

impl Noted {
    /// The engine's latest judgement of the step's document, as a step
    /// records it (`StepRecord::verdict`); none before one was judged.
    pub fn verdict(&self) -> Option<Verdict> {
        self.judged.as_ref().map(|j| Judgement::verdict(j.as_ref()))
    }

    /// The engine's latest judgement of the step's document, when a rule
    /// held: what the page the step stands on shows, which the judge's
    /// outcome reads (`StepRecord::stopped_on`).
    pub fn judgement(&self) -> Option<&Judgement> {
        self.judged.as_ref().and_then(Option::as_ref)
    }

    /// The page shows its `document`-th document ([`EngineNotes::shows`]).
    fn shows(&mut self, document: u32) {
        if document > self.document {
            if document > 1 {
                self.page_opened = false;
            }
            self.document = document;
        }
    }

    /// The step stands at its exit: its document not come, and a way through its exit's proxy being
    /// opened (2026-12-07: some proxies held their tunnels' `CONNECT` up to 10 s).
    pub fn at_exit(&self) -> bool {
        !self.document_came && self.opening_ways > 0
    }

    /// Whether the step reached `signal`.
    pub(crate) fn reached(&self, signal: Signal) -> bool {
        match signal {
            Signal::WayAsked => self.way_asked,
            Signal::DocumentParsed => self.document_parsed.is_some(),
        }
    }
}

/// A stage of a step its engine tells it reached, which whoever waits is woken by
/// ([`EngineNotes::reached`]): its lateness is decided by them (the step runner's `late`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    /// A way through its exit was first asked ([`Noted::way_asked`]).
    WayAsked,
    /// Its document came whole and was parsed ([`Noted::document_parsed`]).
    DocumentParsed,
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
        self.lock().shows(document);
    }

    /// A judgement (`None`: whole) of the `document`-th document, which the
    /// page shows ([`EngineNotes::shows`]); a later one replaces it, and the
    /// page opened once one of that document's opened it, whatever met the
    /// step inside it after. A check it finds is noted with its document; a
    /// page that opens in a later document than the last check found got
    /// past that check ([`Noted::passed_check`]).
    pub fn judged(&self, document: u32, judgement: Option<&Judgement>) {
        let mut noted = self.lock();
        noted.shows(document);
        noted.judged = Some(judgement.cloned());
        noted.page_opened |= Judgement::opens_page(judgement);
        if let Some(check) = judgement
            .filter(|j| j.is_challenge())
            .and_then(|j| j.check.as_ref())
        {
            noted.checked = Some((document, check.id.clone()));
        }
        if noted.page_opened
            && let Some((_, check)) = noted.checked.as_ref().filter(|(at, _)| *at < document)
        {
            noted.passed_check = Some(check.clone());
        }
    }

    /// Wait for `room` in the step's own scraper (a page's place, its
    /// browser up, a renderer's tab), noted while it is waited for: a step
    /// whose deadline comes meanwhile waited on its scraper
    /// ([`Noted::waiting_for_room`]).
    pub async fn room<T>(&self, room: impl Future<Output = T>) -> T {
        self.lock().waiting_for_room = true;
        let taken = room.await;
        self.lock().waiting_for_room = false;
        taken
    }

    /// A way through the step's exit is being opened (its proxy asked for a tunnel to the site),
    /// until the guard is dropped: its answer came, or the opening was given up.
    pub(crate) fn opening_way(&self) -> WayOpening {
        let mut noted = self.lock();
        noted.opening_ways += 1;
        let first = !std::mem::replace(&mut noted.way_asked, true);
        drop(noted);
        if first {
            self.0.told.notify_waiters();
        }
        WayOpening(self.clone())
    }

    /// The runner's step enters `phase`.
    pub(crate) fn enter(&self, phase: Phase) {
        self.lock().phase = phase;
    }

    /// The step went late standing `at`.
    pub(crate) fn went_late(&self, at: WaitedOn) {
        self.lock().late = Some(at);
    }

    /// Note `note` of the step, for whoever reads its task.
    pub fn note(&self, note: impl Into<String>) {
        self.lock().notes.push(note.into());
    }

    /// The step's document came: its reply's head, its page's commit.
    pub fn document_came(&self) {
        self.lock().document_came = true;
    }

    /// The step's document came whole and was parsed, now (owner, 2026-12-08): its page's first
    /// DOMContentLoaded, a browser's or a renderer's; a reply taken as it was sent, which nothing
    /// parses, at the end of its body. A document parsed came. Whoever waits is told.
    pub fn document_parsed(&self) {
        let mut noted = self.lock();
        if noted.document_parsed.is_some() {
            return;
        }
        noted.document_came = true;
        noted.document_parsed = Some(Instant::now());
        drop(noted);
        self.0.told.notify_waiters();
    }

    /// Once the step reached `signal`: woken by each signal it is told, never by a timer.
    pub(crate) async fn reached(&self, signal: Signal) {
        loop {
            // Asked before it is read, so a signal told meanwhile is not missed.
            let told = self.0.told.notified();
            if self.lock().reached(signal) {
                return;
            }
            told.await;
        }
    }

    /// What was noted so far.
    pub fn noted(&self) -> Noted {
        self.lock().clone()
    }

    /// The step's captures took `snapshots`, its actions done, in the
    /// order taken, and its loops went as `loops` say.
    pub fn took(&self, snapshots: Vec<Snapshot>, loops: Vec<LoopRun>) {
        *self.0.snapshots.lock().expect("snapshots lock") = snapshots;
        self.lock().loops = loops;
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
    /// What an action program's `{country}` is. None for the measurement job.
    pub fn country(&self) -> Option<Country> {
        self.job.country
    }

    /// The warm state the step leaves where its engine keeps it: its origin
    /// through its exit, a rotating seed's with its site token, whose window
    /// it ends with.
    pub fn warm_key(&self) -> WarmKey {
        WarmKey {
            origin: self.job.site.origin.clone(),
            exit: self.job.proxy.clone(),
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
    /// When its (last) document was first found ready (at rest, or its time up), before anything
    /// was done on it.
    pub ready: Option<Duration>,
    /// The rule of a live page that held its readiness last.
    pub ready_held_by: Option<String>,
    /// The requests of its activity still open then, as a page not ready names them (the oldest
    /// first): what a step whose deadline comes while its page gets ready says, as the watch says it.
    pub open: Option<String>,
}

#[cfg(test)]
#[path = "../../../tests/unit/interfaces/context/mod.rs"]
mod tests;
