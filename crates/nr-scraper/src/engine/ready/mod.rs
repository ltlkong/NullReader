//! When a live page is ready: the engine measures, the judge decides.

mod sight;

#[cfg(test)]
#[path = "../../../tests/unit/engine/ready/mod.rs"]
mod tests;

use std::time::Duration;

use crate::judge::outcome::Before;
use crate::judge::seed::ReadyRules;
use crate::judge::{
    Activity, Compiled, Frames, Judgement, KEPT_NAVIGATING, Loaders, Loading, MOST_REDIRECTS,
    Measurements, OwnRequest, Probed, Runs, Sent,
};
use futures::future::BoxFuture;
use futures::{FutureExt, StreamExt};
use nr_shared::model::{Failure, FailureReason, WaitedOn};
use serde::Deserialize;
use tokio::time::Instant;

use crate::engine::live::{DocumentFailure, LivePage, PageEvent, PageEvents};
use crate::interfaces::{PageTimes, ScrapeError};

pub(super) use self::sight::Sight;

/// How long a page past its time still has to answer the read of its document before its main
/// thread is taken for stuck.
pub(super) const READ_TIME: Duration = Duration::from_secs(1);

/// Until when to watch a page for a step that ends at `deadline`.
pub(super) fn watch_until(deadline: Instant) -> Instant {
    deadline.checked_sub(READ_TIME).unwrap_or(deadline)
}

/// The in-page probe (`probe.js`), which measures what a live page's main thread does and what it
/// shows.
const PROBE: &str = include_str!("probe.js");

/// The probe called with the judge's parameters `params`, for a page the tool that `runs` it runs
/// (whether the page is a renderer's), with what the Markdown reads an image's address from
/// (`doc_markdown`'s own lists): a reading's new content is what the page's Markdown writes; and
/// which gives the elements of a shadow tree that tree's style rules alone where `scoped` (else the
/// probe reads what it hides as a browser draws it).
pub(super) fn probe_script(params: &crate::judge::Probe, runs: Runs, scoped: bool) -> String {
    let params = serde_json::to_string(params).expect("the probe's parameters are JSON");
    let rendered = runs == Runs::Renderer;
    let images: Vec<&str> = doc_markdown::address::IMAGE_SOURCES
        .into_iter()
        .chain(doc_markdown::address::IMAGE_SOURCE_SETS)
        .collect();
    let written = serde_json::json!({ "image_addresses": images });
    let unscoped = !scoped;
    format!("{}({params}, {rendered}, {written}, {unscoped});\n", PROBE.trim_end())
}

/// What the probe reads of the page (`probe.js` `read`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
struct Reading {
    version: i64,
    /// Changes of the DOM seen since the document began.
    dom: u64,
    loaded: bool,
    unidled: bool,
    busy_ms: u64,
    since_work_ms: Option<u64>,
    /// Pieces of new content seen since the document began.
    pieces: u64,
    shown: u64,
    content: u64,
    /// Loaders in view that the walk brought back.
    brought_back: u64,
    /// Loaders shown by the page's style, wherever they are.
    loaders_shown: u64,
    /// What a renderer's page told past what was taken: its script elements, in order.
    #[serde(default)]
    told: Vec<(Told, String)>,
}

/// What the probe tells of a renderer's script element, with its script's address.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Told {
    /// The page added a script element.
    Added,
    /// A script element ran its script: fired `load`, or `error`.
    Ran,
}

/// A check the page was found showing ([`Watch::judged`]).
struct Checking {
    /// When it was first found.
    found: Instant,
    /// The document the page shows was found showing it: a document it went on to is not, until a
    /// look finds it one.
    shown: bool,
    /// What gives it its time ([`ReadyRules::check_over_at`]).
    ready: ReadyRules,
}

/// What the caller waits for.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Want {
    /// The page at rest.
    pub rest: bool,
    /// Content the page shows changed, or one of its frames went to another document.
    pub changes: bool,
}

/// What a wait came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Moment {
    /// The main frame committed a document; `error_page`: the browser's own, for a document that
    /// failed.
    Committed { error_page: bool },
    /// The document was parsed.
    DomContentLoaded,
    /// The page is ready ([`crate::judge::Readiness`]).
    Rest,
    /// The page shows new content, or one of its frames went to another document (only when
    /// [`Want::changes`]).
    Changed,
    /// The page's time to become ready is up.
    TimeUp,
    /// The main frame committed more documents than the judge lets a page
    /// ([`crate::judge::KEPT_NAVIGATING`]).
    KeptNavigating,
    /// The caller's bound came.
    Until,
    /// The page went away (its events ended).
    Gone,
    /// The page cannot be measured on the document it shows: what failed is [`Watch::failure`].
    Failed,
}

pub(super) type Probe<'p> = BoxFuture<'p, Result<serde_json::Value, ScrapeError>>;

/// A page watched from the start of its navigation.
pub(super) struct Watch {
    activity: Activity,
    cap: Duration,
    /// Documents the main frame committed.
    documents: u32,
    /// The latest document the main frame asked for that failed.
    document_failure: Option<DocumentFailure>,
    /// When the page's time to become ready began.
    document_at: Instant,
    /// When the current document's time to become ready is up in place of its cap
    /// ([`Watch::bound_until`]), until another document commits.
    bound: Option<Instant>,
    /// How long the current document took to come.
    document_time: Option<Duration>,
    /// The document was fetched before the page was opened.
    fetched: bool,
    /// When the main frame set off to the document it is on its way to.
    navigation_at: Option<Instant>,
    pending: Vec<Moment>,
    committed: Option<Instant>,
    dom_content_loaded: Option<Instant>,
    navigating: bool,
    reading: Option<(Reading, Instant)>,
    /// Pieces of content of the reading before the last one.
    pieces_before: u64,
    /// Changes of the DOM of the reading before the last one.
    dom_before: u64,
    /// A renderer's page: what it told so far on the document.
    told_taken: u64,
    /// The probe answers on this document; `false` once the document went away under it or it
    /// failed.
    probe_live: bool,
    /// How the page could not be measured on the document, told as [`Moment::Failed`].
    failed: Option<ScrapeError>,
    /// The probe was not there yet: it is asked again once the document is parsed.
    probe_early: bool,
    /// The page worked since the last reading: a request of its activity ended, or an act of the
    /// request's own began on it (what the act's handlers ask may be told only after the act).
    worked_since_reading: bool,
    /// The walk brought loaders back since the last reading, or an action's target is waited for
    /// ([`Sight`]).
    read_anew: bool,
    /// When the document the page shows was first found ready (at rest, or its time up): what is
    /// done on the page after it (actions, the walk) is not its time to become ready.
    ready: Option<Instant>,
    ready_held_by: Option<String>,
    /// The tool lays the page out: what is in view is measured.
    laid_out: bool,
    /// A renderer runs the page ([`Runs::Renderer`]).
    rendered: bool,
    /// The page left the document watched, and its next one's commit is not heard yet.
    moved: bool,
    /// What the page's refused requests left standing on it ([`PageEvent::LeftBehind`]).
    left_behind: Vec<String>,
    /// What the page was judged by its last look, whatever document it was of.
    judged: Option<Before>,
    /// The check the page was found showing, since no look found it showing none.
    checking: Option<Checking>,
    /// The frames of the document the page shows, each by its tool's id with where its document
    /// stands, in the order they came ([`PageEvent::FrameAt`]).
    frames: Vec<(String, String)>,
    /// Where they stand, as the judge reads them: made again only when they change.
    measured_frames: Frames,
    /// How many times one of its frames came or went to another document.
    frames_went: u64,
}

/// What the watch asks the probe through.
pub(super) trait Probes: Send + Sync {
    /// The value of `expression` in the page's isolated world.
    fn probe(&self, expression: String) -> Probe<'_>;
}

impl<P: LivePage + ?Sized> Probes for P {
    fn probe(&self, expression: String) -> Probe<'_> {
        Box::pin(async move { self.evaluate(&expression).await })
    }
}

/// The expression that makes the probe's `call` on the page's document, telling it first what the
/// page's refused requests left standing on it, when they left anything.
fn probe_call(left_behind: &[String], call: &str) -> String {
    if left_behind.is_empty() {
        return format!("globalThis.__nrProbe ? __nrProbe.{call} : null");
    }
    let selectors = serde_json::to_string(left_behind).expect("selectors are JSON");
    format!("globalThis.__nrProbe ? (__nrProbe.leave({selectors}), __nrProbe.{call}) : null")
}

/// The probe's next reading past `version`; `idle`.
fn next<'p>(
    page: &'p (impl Probes + ?Sized),
    version: i64,
    idle: bool,
    taken: Option<u64>,
    left_behind: &[String],
) -> Probe<'p> {
    let call = match taken {
        Some(taken) => format!("next({version}, {idle}, {taken})"),
        None => format!("next({version}, {idle})"),
    };
    page.probe(probe_call(left_behind, &call))
}

/// A version every reading is past: the probe's reading of the page as it is now.
const AS_IT_IS: i64 = -1;

/// How many open requests a page's failure names, and how many characters of each URL.
const OPEN_NAMED: usize = 3;
const ADDRESS_CHARACTERS: usize = 80;

/// How many characters of an address a debug line of the watch writes.
const LOGGED_CHARACTERS: usize = 120;

/// `address` cut at `characters`, `…` marking the cut.
fn cut(address: &str, characters: usize) -> String {
    match address.char_indices().nth(characters) {
        Some((at, _)) => format!("{}…", &address[..at]),
        None => address.to_string(),
    }
}

/// The requests open, `open` the oldest first, as a failure names them.
fn open_named(open: &[&str]) -> Option<String> {
    if open.is_empty() {
        return None;
    }
    let named: Vec<String> = open
        .iter()
        .take(OPEN_NAMED)
        .map(|address| cut(address, ADDRESS_CHARACTERS))
        .collect();
    let more = match open.len().saturating_sub(OPEN_NAMED) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    Some(format!(
        "{} open, the oldest first: {}{more}",
        open.len(),
        named.join(", ")
    ))
}

/// Which reading of the probe is on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// The next once the page did something.
    Next,
    /// At the main thread's next idle moment, asked at this instant.
    AtIdle(Instant),
    /// The page as it is now.
    AsItIs,
}

impl Watch {
    /// A page whose requests are its `activity`, setting off to its first document now, each of its
    /// documents given `cap` to become ready from its commit.
    pub(super) fn new(activity: Activity, cap: Duration) -> Self {
        let now = Instant::now();
        let rendered = activity.runs() == Runs::Renderer;
        Self {
            activity,
            cap,
            documents: 0,
            document_failure: None,
            document_at: now,
            bound: None,
            document_time: None,
            fetched: false,
            navigation_at: Some(now),
            pending: Vec::new(),
            committed: None,
            dom_content_loaded: None,
            navigating: true,
            reading: None,
            pieces_before: 0,
            dom_before: 0,
            told_taken: 0,
            probe_live: false,
            failed: None,
            probe_early: false,
            worked_since_reading: false,
            read_anew: false,
            ready: None,
            ready_held_by: None,
            laid_out: true,
            rendered,
            moved: false,
            left_behind: Vec::new(),
            judged: None,
            checking: None,
            frames: Vec::new(),
            measured_frames: Frames::default(),
            frames_went: 0,
        }
    }

    /// A page opened on a document already fetched in `took`.
    pub(super) fn fetched(mut self, took: Duration) -> Self {
        self.fetched = true;
        self.document_time = Some(took);
        self.navigation_at = None;
        self
    }

    /// The page was found on another document than the one watched.
    pub(super) fn moved(&mut self, now: Instant) {
        self.moved = true;
        self.document_at = now;
        self.bound = None;
        self.went_on();
    }

    /// The page went on to another document, not judged yet: what it shows is no check until a look
    /// finds it one.
    fn went_on(&mut self) {
        if let Some(checking) = &mut self.checking {
            checking.shown = false;
        }
    }

    /// The document the page shows has until `at` to become ready, in place of its cap.
    pub(super) fn bound_until(&mut self, at: Instant) {
        self.bound = Some(at);
    }

    /// A page its tool does not lay out.
    pub(super) fn without_layout(mut self) -> Self {
        self.laid_out = false;
        self
    }

    /// Its tool lays the page out ([`Watch::without_layout`]).
    pub(super) fn laid_out(&self) -> bool {
        self.laid_out
    }

    /// A renderer runs the page ([`Runs::Renderer`]).
    pub(super) fn rendered(&self) -> bool {
        self.rendered
    }

    /// Documents the main frame committed so far.
    pub(super) fn documents(&self) -> u32 {
        self.documents
    }

    /// When the main frame's last document committed, as heard.
    pub(super) fn committed(&self) -> Option<Instant> {
        self.committed
    }

    /// The document the tool's own error page stands for, as the tool told it.
    pub(super) fn document_failure(&self) -> Option<DocumentFailure> {
        self.document_failure.clone()
    }

    /// The page was judged `judgement` (none: whole) by its reply with `status`. A check it shows
    /// is given its time by `ready` ([`ReadyRules::check_over_at`]) from when it was first found,
    /// on the documents the page goes to while each is found showing one.
    pub(super) fn judged(&mut self, status: u16, judgement: Option<&Judgement>, ready: &ReadyRules) {
        self.judged = judgement.map(|judgement| Before {
            status,
            judgement: judgement.clone(),
        });
        self.checking = judgement
            .filter(|judgement| judgement.is_challenge())
            .map(|_| Checking {
                found: self
                    .checking
                    .as_ref()
                    .map_or_else(Instant::now, |checking| checking.found),
                shown: true,
                ready: ready.clone(),
            });
    }

    /// When the check the page shows is past its bound: none while it shows none.
    pub(super) fn check_over_at(&self) -> Option<Instant> {
        self.checking
            .as_ref()
            .filter(|checking| checking.shown)
            .map(|checking| {
                checking
                    .ready
                    .check_over_at(checking.found, self.activity.vendor_working())
            })
    }

    /// What the page was judged by its last look (none: whole, or not judged yet).
    pub(super) fn last_judged(&self) -> Option<Before> {
        self.judged.clone()
    }

    pub(super) fn times(&self, from: Instant) -> PageTimes {
        let since = |at: Option<Instant>| at.map(|a| a.saturating_duration_since(from));
        PageTimes {
            committed: since(self.committed),
            dom_content_loaded: since(self.dom_content_loaded),
            ready: since(self.ready),
            ready_held_by: self.ready_held_by.clone(),
            open: open_named(&self.activity.open_addresses()),
        }
    }

    /// When the page's time to become ready is up: its document's, or sooner the check it shows
    /// is past its bound; unless a bound was set in their place ([`Watch::bound_until`]).
    pub(super) fn time_up_at(&self) -> Instant {
        self.bound.unwrap_or_else(|| {
            let cap = self.document_at + self.cap;
            self.check_over_at().map_or(cap, |over| over.min(cap))
        })
    }

    /// The failure of a page whose main frame kept navigating.
    pub(super) fn kept_navigating(&self) -> ScrapeError {
        Failure::new(
            FailureReason::NotWhole,
            format!(
                "the page's content is not all there: it kept navigating \
                 (`{KEPT_NAVIGATING}`), {} documents committed, more than {MOST_REDIRECTS}",
                self.documents,
            ),
        )
        .into()
    }

    /// The failure of a page still judged incomplete by `rule` at `now`.
    pub(super) fn unready(&self, rules: &Compiled, rule: &str, now: Instant) -> ScrapeError {
        let waited = now.saturating_duration_since(self.document_at);
        let from = match (self.documents > 0, self.fetched) {
            (true, true) => "its first document's commit",
            (true, false) => "its document's commit",
            (false, _) => "the start of its navigation",
        };
        let time_up = self.documents > 0 && now >= self.time_up_at();
        let ended = if time_up {
            format!(
                "its time to become ready ({} ms) ran out",
                self.time_up_at()
                    .saturating_duration_since(self.document_at)
                    .as_millis()
            )
        } else {
            "the step's time ran out".to_string()
        };
        let held = match Loading::of_rule(rule) {
            Some(loading) => format!(
                "rule `{rule}` still held ({})",
                rules.ready().read(loading, &self.measurements(now))
            ),
            None => format!("rule `{rule}` still held"),
        };
        let open = match open_named(&self.activity.open_addresses()) {
            Some(open) => format!("; {open}"),
            None => String::new(),
        };
        let reason = if time_up {
            FailureReason::NotWhole
        } else {
            FailureReason::Timeout
        };
        Failure::new(
            reason,
            format!(
                "page still incomplete when {ended}, {} ms after {from}: {held}{open}",
                waited.as_millis(),
            ),
        )
        .waiting_on(WaitedOn::Site)
        .into()
    }

    /// The page's measurements now.
    pub(super) fn measurements(&self, now: Instant) -> Measurements {
        let counted = self.activity.counted(now);
        let reading = self.reading.as_ref().map(|(r, at)| {
            let since = now.saturating_duration_since(*at).as_millis() as u64;
            Probed {
                unidled_work: r.unidled,
                busy_ms: if r.unidled { r.busy_ms + since } else { 0 },
                since_work_ms: r.since_work_ms.map(|s| s + since),
                new_content: r.pieces.saturating_sub(self.pieces_before),
                shown_characters: r.shown,
                content_characters: r.content,
                loaders: if self.laid_out {
                    Loaders::BroughtBack(r.brought_back)
                } else {
                    Loaders::Shown(r.loaders_shown)
                },
                // Its DOM changed, and still grows: not animation.
                dom_growing: self
                    .rendered
                    .then_some(r.dom > self.dom_before && self.activity.dom_grows()),
            }
        });
        Measurements {
            runs: Some(self.activity.runs()),
            document_ms: self.document_time.map(|t| t.as_millis() as u64),
            documents: u64::from(self.documents),
            document_loaded: self.dom_content_loaded.is_some()
                || self.reading.as_ref().is_some_and(|(r, _)| r.loaded),
            navigating: self.navigating,
            requests_open: counted.requests_open,
            own_data_open: counted.own_data_open,
            newest_request_ms: counted.newest_request_ms,
            own_data_refused: counted.own_data_refused,
            parts_held: counted.parts_held,
            since_activity_ended_ms: counted.since_ended_ms,
            // While the probe answers on the document, it reads the page again after each end of a
            // request of its activity, after each act of the request's own, after the walk brought
            // loaders back, and when an action's target is waited for.
            unread: self
                .probe_live
                .then_some(self.reading.is_none() || self.worked_since_reading || self.read_anew),
            reading,
            frames: self.measured_frames.clone(),
        }
    }

    /// The page's own requests its site did not serve as asked, as the judge reads them.
    pub(super) async fn own_requests<P: LivePage + ?Sized>(
        &mut self,
        page: &P,
        until: Instant,
    ) -> Result<Vec<OwnRequest>, ScrapeError> {
        for id in self.activity.bodies_wanted() {
            let body = tokio::time::timeout_at(until, page.reply_body(&id))
                .await
                .map_err(|_| {
                    ScrapeError::engine(
                        "own request's body",
                        "the reply's body was not read in the read's time",
                    )
                })??;
            self.activity.body(&id, Some(&body));
        }
        Ok(self.activity.own_requests())
    }

    /// Take in the events the tool has told by now, waiting for none: every one, however many. Out
    /// of the runtime's budget a task has for one go, a stream with events in it answers as if none
    /// were told, so the events are taken outside it.
    fn drain(&mut self, events: &mut PageEvents) {
        if self.pending.contains(&Moment::Gone) {
            return;
        }
        while let Some(event) = tokio::task::coop::unconstrained(events.next()).now_or_never() {
            if let Some(event) = event {
                self.event(event, Instant::now());
            } else {
                self.pending.push(Moment::Gone);
                return;
            }
        }
    }

    fn event(&mut self, event: PageEvent, now: Instant) {
        match event {
            PageEvent::RequestSent {
                id,
                url,
                kind,
                document,
                listing,
                ..
            } => self.activity.sent(
                id,
                Sent {
                    url: &url,
                    kind,
                    document: document.as_deref(),
                    listing,
                },
                now,
            ),
            PageEvent::RequestHeld { id } => self.activity.held(&id),
            PageEvent::RequestReleased { id } => self.activity.released(&id, now),
            // What was read before the act says nothing of the page after it: it is read again at
            // its next idle moment before it can be at rest.
            PageEvent::Acted => {
                self.activity.acted();
                self.worked_since_reading = true;
            }
            PageEvent::LeftBehind { selector } => {
                if !self.left_behind.contains(&selector) {
                    self.left_behind.push(selector);
                }
            }
            // A redirect the tool told no status for says nothing the judge reads of the reply.
            PageEvent::RequestRedirected {
                id,
                status,
                headers,
            } => {
                if let Some(status) = status {
                    self.activity.redirected(&id, status, &headers);
                }
            }
            PageEvent::ReplyBegan {
                id,
                status,
                headers,
            } => {
                if self.activity.began(&id, status, &headers, now) {
                    self.worked_since_reading = true;
                }
            }
            PageEvent::RequestEnded { id, ended } => {
                if self.activity.ended(&id, ended, now) {
                    self.worked_since_reading = true;
                }
            }
            PageEvent::DocumentFailed(failure) => self.document_failure = Some(failure),
            PageEvent::NavigationStarted => {
                self.navigating = true;
                // A navigation is told more than once (asked, then set off): it started at the
                // first.
                self.navigation_at.get_or_insert(now);
            }
            PageEvent::NavigationEnded => {
                self.navigating = false;
                self.navigation_at = None;
            }
            PageEvent::Committed { url, error_page } => {
                self.documents += 1;
                // A document the page was found on before its commit was told has its time from
                // then (`Watch::moved`).
                let moved = std::mem::take(&mut self.moved);
                if !error_page {
                    self.document_failure = None;
                }
                let set_off = self.navigation_at.take();
                if !self.fetched {
                    self.document_time = set_off.map(|at| now.saturating_duration_since(at));
                    if set_off.is_none() {
                        self.fails(ScrapeError::engine(
                            "page",
                            "the tool told the commit of a document whose navigation it never \
                             told set off: the time the document took to come is not measured",
                        ));
                    }
                }
                if !moved && (!self.fetched || self.documents == 1) {
                    self.document_at = now;
                }
                self.bound = None;
                self.committed = Some(now);
                self.dom_content_loaded = None;
                self.ready = None;
                self.navigating = false;
                self.reading = None;
                self.pieces_before = 0;
                self.dom_before = 0;
                self.told_taken = 0;
                self.probe_live = !error_page;
                self.probe_early = false;
                self.worked_since_reading = false;
                self.read_anew = false;
                // The document's frames are its own.
                self.frames.clear();
                self.frames_changed();
                self.went_on();
                self.activity.document(&url);
                self.pending.push(Moment::Committed { error_page });
            }
            PageEvent::DomContentLoaded => {
                if self.dom_content_loaded.is_none() {
                    self.dom_content_loaded = Some(now);
                    self.pending.push(Moment::DomContentLoaded);
                }
                // The probe not there yet is asked again once the document is parsed.
                self.probe_early = false;
            }
            // What the page still loads then is in its requests.
            PageEvent::Loaded => {}
            PageEvent::FrameAt { frame, url } => self.frame_at(frame, url),
            PageEvent::FrameGone { frame } => {
                self.frames.retain(|(f, _)| *f != frame);
                self.frames_changed();
            }
        }
    }

    /// `frame` of the page stands at a document at `url`.
    fn frame_at(&mut self, frame: String, url: String) {
        match self.frames.iter_mut().find(|(f, _)| *f == frame) {
            Some((_, stood)) if *stood == url => return,
            Some((_, stood)) => {
                tracing::debug!(%frame, %url, from = %stood, "a frame's document went on");
                *stood = url;
            }
            None => {
                tracing::debug!(%frame, %url, "a frame came");
                self.frames.push((frame, url));
            }
        }
        self.frames_went += 1;
        self.frames_changed();
    }

    /// The page's frames changed: what the judge reads of them is made again.
    fn frames_changed(&mut self) {
        self.measured_frames = Frames::of(self.frames.iter().map(|(_, url)| url.as_str()));
    }

    /// What the probe of a renderer's page told so far, for it to tell what is past it.
    fn taken(&self) -> Option<u64> {
        self.rendered.then_some(self.told_taken)
    }

    /// How the page could not be measured on the document ([`Moment::Failed`]).
    pub(super) fn failure(&mut self) -> ScrapeError {
        self.failed
            .take()
            .expect("a failure to measure is told with what failed")
    }

    /// The page cannot be measured on the document: its readiness cannot be read.
    fn fails(&mut self, err: ScrapeError) {
        self.failed = Some(err);
        self.pending.push(Moment::Failed);
    }

    /// The probe failed on the document.
    fn probe_fails(&mut self, err: ScrapeError) {
        self.probe_live = false;
        self.fails(err);
    }

    /// One debug line for each data request still on its way, with no reply yet.
    fn log_open_data(&self, at: &'static str, now: Instant) {
        if !tracing::enabled!(tracing::Level::DEBUG) {
            return;
        }
        for open in self.activity.open_data(now) {
            tracing::debug!(
                at,
                id = open.id,
                url = cut(open.url, LOGGED_CHARACTERS),
                for_ms = open.for_ms,
                counts = open.counts,
                "data request still open, no reply yet"
            );
        }
    }

    /// A probe's answer, asked once the document was parsed or before (`parsed`).
    fn answer(
        &mut self,
        answer: Result<serde_json::Value, ScrapeError>,
        parsed: bool,
        now: Instant,
    ) -> bool {
        match answer {
            Ok(serde_json::Value::Null) => {
                // Not there yet; asked of the parsed document, not on it.
                if parsed {
                    self.probe_fails(ScrapeError::engine(
                        "probe",
                        "the probe is not on the page's parsed document",
                    ));
                } else if self.dom_content_loaded.is_none() {
                    self.probe_early = true;
                }
                false
            }
            Ok(value) => match serde_json::from_value::<Reading>(value) {
                Ok(mut reading) => {
                    let before = self.reading.as_ref().map_or(0, |(r, _)| r.pieces);
                    let new = reading.pieces.saturating_sub(before);
                    let dom_before = self.reading.as_ref().map_or(0, |(r, _)| r.dom);
                    // A script an element ran is a request of the page's activity ended.
                    let told = std::mem::take(&mut reading.told);
                    self.told_taken += told.len() as u64;
                    let mut ran = false;
                    for (told, url) in told {
                        match told {
                            Told::Added => self.activity.script_added(&url),
                            Told::Ran => ran |= self.activity.script_ran(&url, now),
                        }
                    }
                    // Each reading strikes or forgives the places whose requests of the activity's
                    // kinds ended since (a script an element ran among them), whatever else is on
                    // its way, and the DOM when it changed, by its new content.
                    self.activity.reading(new, reading.dom > dom_before);
                    self.worked_since_reading = ran;
                    self.read_anew = false;
                    self.pieces_before = before;
                    self.dom_before = dom_before;
                    self.reading = Some((reading, now));
                    new > 0
                }
                Err(err) => {
                    self.probe_fails(ScrapeError::engine(
                        "probe",
                        format!("its reading does not read: {err}"),
                    ));
                    false
                }
            },
            // The document went away under it: it is asked again on the next document.
            Err(ScrapeError::Moved(why)) => {
                tracing::debug!(%why, "the probe's document went away under it");
                self.probe_live = false;
                false
            }
            Err(err) => {
                self.probe_fails(err);
                false
            }
        }
    }

    /// Watch `page` through `events` until something `want` asks for, a document's commit or parse,
    /// its time up, or `until`.
    #[expect(
        clippy::disallowed_methods,
        reason = "the watch wakes when a rule's elapsed-time test turns, at the document's cap or the caller's bound: upper bounds and the rules' thresholds, not a time of its own"
    )]
    pub(super) async fn wait<P: Probes + ?Sized>(
        &mut self,
        page: &P,
        events: &mut PageEvents,
        rules: &Compiled,
        want: Want,
        until: Instant,
    ) -> Moment {
        let mut probe: Option<Probe<'_>> = None;
        // Which reading the probe on its way gives.
        let mut asked = Asked::Next;
        // Whether the document was parsed when the probe on its way was asked.
        let mut parsed = false;
        // A main thread with no idle moment this long counts as idle.
        let busy_long = rules.ready().busy_long();
        // The document what is on its way was asked of.
        let mut document = self.documents;
        // How many of what the page's refused requests left standing the probe on its way was told.
        let mut left = self.left_behind.len();
        // Where the page's frames stood as the wait began.
        let frames_went = self.frames_went;
        loop {
            // Every event told by now before the page is measured: two told together are taken
            // together.
            self.drain(events);
            if self.documents != document {
                // Asked again, of the new document.
                document = self.documents;
                probe = None;
            }
            if left != self.left_behind.len() {
                // Asked again, told what was left standing since: a reading asked before counts it
                // as loaders.
                left = self.left_behind.len();
                probe = None;
            }
            if self.worked_since_reading && asked == Asked::Next {
                // Asked again, for a reading once the main thread is idle.
                probe = None;
            }
            if !self.pending.is_empty() {
                return self.pending.remove(0);
            }
            if want.changes && self.frames_went != frames_went {
                return Moment::Changed;
            }
            let now = Instant::now();
            let measured = self.measurements(now);
            let readiness = rules.ready().of(&measured);
            if rules.ready().kept_navigating(&measured) {
                self.ready_held_by = Some(KEPT_NAVIGATING.to_string());
                return Moment::KeptNavigating;
            }
            if let Some(loading) = readiness.loading {
                self.ready_held_by = Some(loading.rule());
            }
            if want.rest && readiness.loading.is_none() && !self.moved {
                self.ready.get_or_insert(now);
                tracing::debug!(?measured, probe = self.probe_live, "page at rest");
                self.log_open_data("at rest", now);
                return Moment::Rest;
            }
            if self.documents > 0 && now >= self.time_up_at() {
                self.ready.get_or_insert(now);
                tracing::debug!(?measured, loading = ?readiness.loading, "page's time up");
                self.log_open_data("its time up", now);
                return Moment::TimeUp;
            }
            if now >= until {
                if want.rest {
                    self.log_open_data("the caller's bound", now);
                }
                return Moment::Until;
            }
            if probe.is_some()
                && let Asked::AtIdle(at) = asked
                && now >= at + busy_long
            {
                // No idle moment came: the thread counts as idle, and the page is read as it is.
                asked = Asked::AsItIs;
                parsed = self.dom_content_loaded.is_some();
                probe = Some(next(page, AS_IT_IS, false, self.taken(), &self.left_behind));
            }
            if probe.is_none() && self.probe_live && !self.probe_early {
                // A page whose loaders the walk brought back since its last reading, or whose
                // action's target is waited for, is read as it is.
                let version = match &self.reading {
                    Some((r, _)) if !self.read_anew => r.version,
                    _ => AS_IT_IS,
                };
                // After a request of its activity ended, an act of the request's own, or a reading
                // with new content or a DOM still growing, the page is read again at its next idle
                // moment.
                let idle = self.worked_since_reading
                    || measured
                        .reading
                        .as_ref()
                        .is_some_and(|r| r.new_content > 0 || r.dom_growing == Some(true));
                asked = if idle {
                    Asked::AtIdle(now)
                } else {
                    Asked::Next
                };
                parsed = self.dom_content_loaded.is_some();
                probe = Some(next(page, version, idle, self.taken(), &self.left_behind));
            }
            let mut wake = until;
            if self.documents > 0 {
                wake = wake.min(self.time_up_at());
            }
            if let Some(after) = readiness.next_change {
                wake = wake.min(now + after);
            }
            if probe.is_some()
                && let Asked::AtIdle(at) = asked
            {
                wake = wake.min(at + busy_long);
            }
            let probing = probe.is_some();
            tokio::select! {
                // Events the tool already told come before a reading.
                biased;
                event = events.next() => match event {
                    Some(event) => self.event(event, Instant::now()),
                    None => return Moment::Gone,
                },
                answer = async { probe.as_mut().expect("probing").await }, if probing => {
                    probe = None;
                    if self.answer(answer, parsed, Instant::now()) && want.changes {
                        return Moment::Changed;
                    }
                }
                () = tokio::time::sleep_until(wake) => {}
            }
        }
    }
}
