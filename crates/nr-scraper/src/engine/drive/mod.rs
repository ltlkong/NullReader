//! The one driver of a live page, browser or renderer ([`Drive`]): watch
//! until ready ([`crate::engine::ready`]), read and judge, act, judge again
//! after each act, and hand over. Engines supply only their part
//! ([`Part`]): the document's reply, what page failures mean, pre-read work
//! and the hand-over form. Every page is set up the same way first
//! ([`Drive::prepare`]: session localStorage, probe and tool scripts in the
//! isolated world, request policy, document counting).
//!
//! Readiness: watched from commit, judged in full once parsed (challenge,
//! withheld), and taken when the judge's readiness statement holds; still
//! incomplete at its time limit fails the step. Reads always cover the
//! whole document the watch is on ([`LivePage::documents`]); if the page
//! navigates, the new document is watched with its own time, and acts are
//! not repeated (the walk is per document). Delivered pages include their
//! frames as `srcdoc` ([`LivePage::framed_html`]); only the main document
//! is judged.
//!
//! Acting goes through the actions module: judged-page actions, then
//! request or planner site actions, or the walk ([`crate::actions::Walk`])
//! for steps without actions (not on withheld pages, and scrolled back
//! before answering a check), plus the rest-time walk decisions seen via
//! [`ready::Sight`]. Judged-page actions get the page's readiness time
//! (`ready.most_ms`); outside-service units get the step deadline
//! ([`Watch::bound_until`]), and their non-site failures are the step's.
//! Unit document scripts are released on each judgement except for a unit
//! still to act.
//!
//! Engine differences:
//! * Browser pages are read as they load; renderer pages (`Runs::Renderer`)
//!   are read once ready or out of time, after cutting pending requests
//!   ([`Part::before_read`]), and challenges are never waited out.
//! * A renderer page that navigates mid-read is [`ScrapeError::Moved`]
//!   (sent on to a heavy scraper).
//! * Layout-dependent work is only done when laid out ([`Watch::laid_out`]).

mod load;

use std::sync::Arc;

use crate::actions::{Act, Acting, Done, Outside, PageError, Seen, Snapshots, WALK_SCREENS, Walk};
use crate::engine::live::{DocumentFailure, DocumentResponse, LivePage, PageEvents};
use crate::interfaces::helpers::Exit;
use crate::interfaces::{FetchContext, ScrapeError};
use crate::judge::outcome::WentTo;
use crate::judge::{Judge, Judged, Judgement, Reply, Runs, outcome};
use async_trait::async_trait;
use http::HeaderMap;
use http::header::{CONTENT_ENCODING, CONTENT_LENGTH};
use nr_shared::model::{Blame, Failure, FailureReason, Verb, WaitedOn};
use tokio::time::Instant;

pub(crate) use self::load::Load;
use super::local_storage::LocalStorage;
use super::ready::{self, Moment, Want, Watch, probe_script};
use super::requests::PagePolicy;

/// What the browser drew of the page ([`crate::judge::Drawing`]), as the engine's
/// in-page probe reads it: asked in the call that reads the page's HTML, so
/// that the two are of the same moment. A page with no probe has none.
const DRAWING: &str = "globalThis.__nrProbe ? __nrProbe.drawing() : null";

/// A page the driver drives: read as every live page is, and acted on by
/// the actions module.
pub(crate) trait Driven: LivePage + crate::actions::Page {
    /// The page as the actions module acts on it.
    fn acted(&mut self) -> &mut dyn crate::actions::Page;

    /// The page as the actions module sees it.
    fn seen(&self) -> &dyn crate::actions::Page;
}

impl<T: LivePage + crate::actions::Page> Driven for T {
    fn acted(&mut self) -> &mut dyn crate::actions::Page {
        self
    }

    fn seen(&self) -> &dyn crate::actions::Page {
        self
    }
}

/// What the page failing on its own is, for its engine to say what that
/// is to the step ([`Part::failure`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failing {
    /// Its main thread answered no read past its time to become ready.
    Stuck,
    /// It went away (its events ended).
    Gone,
    /// It went to a document that failed, its tool's own error page in its
    /// place: which, the status of the reply it got and why, as the tool
    /// told it (none when it told none). One its tool failed for the
    /// site's reply alone is the site's reply ([`ScrapeError::WentTo`]).
    ErrorPage(Option<DocumentFailure>),
}

/// What is an engine's own in driving its page.
#[async_trait]
pub(crate) trait Part: Send + Sync {
    /// Its tool's page.
    type Page: Driven + ?Sized;
    /// What the page is handed over as.
    type Handed: Send;

    /// The reply the document the page shows came with (its status,
    /// headers and the address the page stands at by it, which the page is
    /// judged and handed over at): without it there is nothing to judge
    /// the page by, and none is made up.
    async fn reply(&self, page: &Self::Page) -> Result<DocumentResponse, ScrapeError>;

    /// What the page failing on its own is to the step.
    fn failure(&self, failing: Failing) -> ScrapeError;

    /// The headers of the site's own reply that `failure`'s document got,
    /// for which alone its tool failed it (an error status with no body:
    /// [`DocumentFailure::bodyless`]); none when it failed otherwise, or
    /// the reply was not the site's. By default, as the tool tells it.
    fn sites_reply<'f>(&self, failure: &'f DocumentFailure) -> Option<&'f HeaderMap> {
        failure.bodyless.as_ref()
    }

    /// Done before each read of the page.
    fn before_read(&self) {}

    /// Hand the page over as `look` judged it, all of the document `look`
    /// was read of: a page that went to another document since
    /// ([`Watched::held`]) hands over nothing ([`ScrapeError::Moved`]).
    async fn hand_over(
        &self,
        page: &mut Self::Page,
        look: Look,
        watched: Watched<'_>,
    ) -> Result<Self::Handed, ScrapeError>;
}

/// The page as it was judged in full.
pub(crate) struct Look {
    pub final_url: String,
    pub status: u16,
    /// Its reply's headers, but its framing (`Content-Length`,
    /// `Content-Encoding`): the document judged is the page's own bytes.
    pub headers: HeaderMap,
    /// Its document, all of it, as it was judged.
    pub judged: Judged,
    /// What the page shows is its tool's own page for a reply with no
    /// body: the site sent no document.
    pub no_document: bool,
}

impl Look {
    pub(crate) fn judgement(&self) -> Option<&Judgement> {
        self.judged.held.judgement.as_ref()
    }

    /// The kind of check the page shows.
    fn check(&self) -> Option<&str> {
        self.judgement()
            .and_then(|j| j.check.as_ref())
            .map(|check| check.id.as_str())
    }

    /// A challenge that clears with no hand on the page: the browser
    /// waits it out.
    fn waits_out(&self) -> bool {
        self.judgement().is_some_and(Judgement::clears_unattended)
    }

    /// Withheld: waiting does not make the page whole (any judgement but
    /// one of a page whose content is not all there yet).
    fn withheld(&self) -> bool {
        self.judgement().is_some_and(|j| !j.is_incomplete())
    }
}

/// The page's documents as its watch counts them: how many its main frame
/// had committed before it was watched ([`LivePage::documents`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Documents {
    before: u64,
}

impl Documents {
    /// Of `page` before it is sent to its document.
    pub(crate) async fn of<P: LivePage + ?Sized>(page: &P) -> Self {
        Self {
            before: page.documents().await,
        }
    }

    /// Whether `page` still shows the document `watch` is on: it committed
    /// none the watch has not heard of, up to its last answer. Else what
    /// was read of it since the watch's last look is of no one document
    /// ([`ScrapeError::Moved`]).
    async fn held<P: LivePage + ?Sized>(self, page: &P, watch: &Watch) -> Result<(), ScrapeError> {
        let shown = page.documents().await;
        let watched = self.before + u64::from(watch.documents());
        if shown == watched {
            Ok(())
        } else {
            Err(ScrapeError::Moved(format!(
                "document {shown} of the page, {watched} watched"
            )))
        }
    }
}

/// The document a page is handed over of: the one its watch is on.
pub(crate) struct Watched<'a> {
    watch: &'a Watch,
    documents: Documents,
}

impl Watched<'_> {
    /// Whether `page` still shows the document the watch is on; else what
    /// was read of it since is of no one document ([`ScrapeError::Moved`]).
    pub(crate) async fn held<P: LivePage + ?Sized>(&self, page: &P) -> Result<(), ScrapeError> {
        self.documents.held(page, self.watch).await
    }

    /// When the document the watch is on committed: its reply had come.
    pub(crate) fn committed(&self) -> Result<Instant, ScrapeError> {
        self.watch.committed().ok_or_else(|| {
            ScrapeError::engine("the document's reply", "the page told no commit of it")
        })
    }
}

/// What a walk of the page does ([`Drive::walking`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stride {
    /// Down, once its document is ready ([`Walk::down`]).
    Down,
    /// What it does with the page at rest ([`Walk::at_rest`]).
    AtRest,
    /// Back to where it began ([`Walk::back`]).
    Back,
}

/// The page went to a document its tool showed its own error page for. One
/// its tool failed for the site's reply alone (an error status with no
/// body, [`Part::sites_reply`]) is the site's reply, which the judge says
/// what it is by what the page was judged before it
/// ([`ScrapeError::WentTo`]); any other (no reply, a body that broke, a
/// reply that was not the site's) is the page failing on its own, as its
/// engine says ([`Failing::ErrorPage`]).
fn went_to<T: Part>(part: &T, judge: &Judge, watch: &Watch) -> ScrapeError {
    let failure = watch.document_failure();
    let replied = failure.as_ref().and_then(|failure| {
        let headers = part.sites_reply(failure)?;
        Some((failure.status?, judge.proxy_wrote(headers)))
    });
    match (failure, replied) {
        (Some(failure), Some((status, proxy_wrote))) => ScrapeError::went_to(
            WentTo {
                status,
                proxy_wrote,
                before: watch.last_judged(),
            },
            "the page went to a document its tool showed its own error page for",
            failure,
        ),
        (failure, _) => part.failure(Failing::ErrorPage(failure)),
    }
}

/// The page went to another document as its step's time to watch it ran
/// out: it did not become ready in the time it had.
fn moved_out_of_time() -> ScrapeError {
    Failure::new(
        FailureReason::Timeout,
        "the page went to another document as its step's time ran out",
    )
    .waiting_on(WaitedOn::Site)
    .into()
}

/// One page driven for a step.
pub(crate) struct Drive<'a> {
    pub ctx: &'a FetchContext,
    pub judge: &'a Judge,
    pub acting: &'a Acting,
    /// The action verbs the page's tool runs.
    pub can: &'a [Verb],
    /// The page's request policy, whose counts go to the step's record and
    /// through which its events pass.
    pub policy: &'a Arc<PagePolicy>,
    /// When the step began: the page's times in its record are from then.
    pub started: Instant,
}

/// A page set up to be driven ([`Drive::prepare`]), before it is sent to
/// its document.
pub(crate) struct Prepared {
    /// Its events, through its request policy.
    pub events: PageEvents,
    /// What watches it until it is ready.
    pub watch: Watch,
    /// The documents it had committed before it was watched.
    pub documents: Documents,
}

impl Drive<'_> {
    /// Set `page`, which its tool runs as `runs` says, up to be driven,
    /// before it is sent to its document: the step's session's
    /// localStorage planted in every document it loads, the engine's probe
    /// put into its isolated world and `scripts` after it, its events (as
    /// `tell` makes them of what its tool tells) passed through its
    /// request policy, and the documents it committed counted.
    pub(crate) async fn prepare<'s, P: LivePage + ?Sized>(
        &self,
        page: &mut P,
        runs: Runs,
        scripts: impl IntoIterator<Item = &'s str>,
        tell: impl FnOnce(PageEvents) -> PageEvents,
    ) -> Result<Prepared, ScrapeError> {
        if let Some(local_storage) = LocalStorage::of(self.ctx.session.as_deref()) {
            local_storage.plant(page).await?;
        }
        page.add_world_script(&probe_script(&self.judge.probe(), runs))
            .await?;
        for script in scripts {
            page.add_world_script(script).await?;
        }
        let events = self.policy.events(tell(page.events().await?));
        let watch = Watch::new(self.judge.activity(runs), self.judge.set().ready().most());
        let documents = Documents::of(&*page).await;
        Ok(Prepared {
            events,
            watch,
            documents,
        })
    }

    /// Drive `page`, as it was set up ([`Drive::prepare`]) and then sent to
    /// its document, until it is handed over by `part`.
    pub(crate) async fn drive<T: Part>(
        &self,
        part: &T,
        page: &mut T::Page,
        prepared: Prepared,
    ) -> Result<T::Handed, ScrapeError> {
        let Prepared {
            mut events,
            mut watch,
            documents,
        } = prepared;
        let (events, watch) = (&mut events, &mut watch);
        let ctx = self.ctx;
        let load = Load::of(ctx.delivers(), ctx.loads());
        let local_storage = LocalStorage::of(ctx.session.as_deref());
        // What was done on the page is done once in the step, whatever
        // documents the page goes to: a solver unit acts once, the step's
        // actions run once.
        let mut done = Done::default();
        // The step's own actions run once (a step that delivers the page:
        // any other runs none).
        let mut acted = !load.request_actions || ctx.actions().is_empty();
        // Something was done on the page since it was first watched.
        let mut acted_on = false;
        // A user's step whose request gives no actions has each document
        // the page shows walked down once it is ready; one with actions is
        // walked only by its own `scroll`, a step that delivers no page
        // never, a page its tool
        // does not lay out never. The walk of the document the page shows,
        // by the watch's count of its documents.
        let walks = load.walks && ctx.actions().is_empty() && watch.laid_out();
        let mut walk: Option<(u32, Walk)> = None;
        // A step that may ask an outside solving service gives a unit that
        // asks one its exit (none: out directly), which the scraper holds.
        let exit = if ctx.may_ask_outside() {
            Exit::of_seed(ctx.proxy())?
        } else {
            None
        };
        // A page that went to another document while it was read, acted on
        // or handed over is watched on: the document it went to is read,
        // acted on and handed over once ready, with its own time.
        'watched: loop {
            let (mut look, mut moment) = self
                .wait_ready(
                    part,
                    &*page,
                    (events, watch, documents),
                    load,
                    &done,
                    acted_on,
                )
                .await?;
            // Judged-page actions, then the step's actions or walk, only for pages not
            // withheld. Judged-page actions get the page's readiness time, except
            // outside-service units, which get the step's. A unit that gives up passes
            // the page to the next unit; with none left the step ends so the next
            // route can open. A non-site outside-service failure ends the step.
            loop {
                // A check is answered with the page as it came: the walk of
                // its document is taken back first, and one after the
                // answer begins anew.
                if look
                    .judgement()
                    .is_some_and(|j| j.is_challenge() && j.check.is_some())
                    && let Some((document, mut walked)) = walk.take()
                    && document == watch.documents()
                {
                    self.walking(&*page, (events, watch), &mut walked, Stride::Back)
                        .await?;
                }
                let judgement = look.judgement();
                let seen = Seen {
                    check: judgement
                        .and_then(|j| j.check.as_ref())
                        .map(|c| c.id.as_str()),
                    vendor: judgement.and_then(|j| j.vendor.as_deref()),
                    drawn_in: judgement.and_then(|j| j.drawn_in.as_deref()),
                    url: &look.final_url,
                };
                let rules = self.judge.set();
                let solving = ctx.deadline.min(Instant::now() + rules.ready().most());
                let outside = ctx.may_ask_outside().then(|| Outside {
                    deadline: ready::watch_until(ctx.deadline),
                    exit: exit.as_ref(),
                });
                let act = {
                    let mut sight = ready::Sight::new(watch, events, &rules);
                    self.acting
                        .on(
                            page.acted(),
                            &mut sight,
                            seen,
                            self.can,
                            ctx.country(),
                            &mut done,
                            solving,
                            outside,
                        )
                        .await
                };
                if let Act::Solver { outside: true, .. } = &act {
                    watch.bound_until(ctx.deadline);
                }
                match act {
                    Act::Nothing if look.withheld() => break,
                    Act::Nothing if !acted => {
                        acted = true;
                        let mut sight = ready::Sight::new(watch, events, &rules);
                        // Each capture reads the page as its hand-over does.
                        let most =
                            usize::try_from(ctx.job.traffic_left_bytes).unwrap_or(usize::MAX);
                        let mut snapshots = Snapshots::new(most, ready::watch_until(ctx.deadline));
                        self.acting
                            .request(
                                page.acted(),
                                &mut sight,
                                ctx.actions(),
                                ctx.site_actions(),
                                &mut snapshots,
                                ctx.deadline,
                            )
                            .await?;
                        ctx.notes.took(snapshots.into_taken());
                    }
                    // The document is walked down once it is ready, and
                    // at each moment it is at rest after, the walk does
                    // what it does then (walks on, brings the loaders in
                    // the view back, looks back), until it does nothing.
                    Act::Nothing
                        if walks
                            && (moment == Moment::Rest
                                || walk.as_ref().is_none_or(|(document, _)| {
                                    *document != watch.documents()
                                })) =>
                    {
                        let document = watch.documents();
                        let stride = match &walk {
                            Some((walked, _)) if *walked == document => Stride::AtRest,
                            _ => {
                                walk = Some((document, Walk::new(WALK_SCREENS)));
                                Stride::Down
                            }
                        };
                        let (_, walked) = walk.as_mut().expect("the document's walk");
                        // One the walk does nothing more with is done.
                        if !self
                            .walking(&*page, (events, watch), walked, stride)
                            .await?
                        {
                            break;
                        }
                    }
                    Act::Nothing => break,
                    // A unit that asked an outside service and failed by no
                    // doing of the site (its reason's blame: the service's key,
                    // reach or time, the exit's proxy) fails the step; what
                    // the site's check withstood leaves it challenged.
                    Act::Solver {
                        outside: true,
                        outcome: Err(failure),
                        ..
                    } if failure.reason.blame() != Blame::Site => return Err(failure.into()),
                    Act::Solver {
                        check,
                        outcome: Err(failure),
                        ..
                    } => {
                        let why = &failure.message;
                        tracing::info!(url = %ctx.url(), %check, %why, "solver unit gave up");
                        if !self.acting.solves(&check, &done, ctx.may_ask_outside()) {
                            break;
                        }
                    }
                    // A program that failed fails the step, saying why.
                    Act::Program {
                        id,
                        outcome: Err(mut failure),
                    } => {
                        failure.message = format!("the program {id}: {}", failure.message);
                        return Err(failure.into());
                    }
                    Act::Unread(PageError::Moved(why)) => {
                        self.moved(watch, &why)?;
                        continue 'watched;
                    }
                    Act::Unread(err) => {
                        return Err(ScrapeError::engine("which program is the page's", err));
                    }
                    act => tracing::debug!(url = %ctx.url(), ?act, "acted on the page"),
                }
                acted_on = true;
                (look, moment) = self
                    .wait_ready(
                        part,
                        &*page,
                        (events, watch, documents),
                        load,
                        &done,
                        acted_on,
                    )
                    .await?;
            }
            // A page still loading when its time ran out is not delivered.
            if load.ready
                && matches!(moment, Moment::TimeUp | Moment::Until)
                && let Some(j) = look.judgement().filter(|j| j.is_incomplete())
            {
                return Err(watch.unready(&self.judge.set(), &j.rule, Instant::now()));
            }
            // The page is taken with its session whole or not at all.
            if let Some(local_storage) = &local_storage {
                match local_storage.check(&*page, self.read_by(watch)).await {
                    Ok(()) => {}
                    Err(ScrapeError::Moved(why)) => {
                        self.moved(watch, &why)?;
                        continue;
                    }
                    Err(err) => return Err(err),
                }
            }
            // A user's step's page that is delivered is handed over with
            // the frames it shows read into its document.
            if load.frames && !look.no_document && outcome::delivered(look.status, look.judgement())
            {
                match self.framed(part, &*page, watch, documents, &mut look).await {
                    Ok(()) => {}
                    Err(ScrapeError::Moved(why)) => {
                        self.moved(watch, &why)?;
                        continue;
                    }
                    Err(err) => return Err(err),
                }
            }
            let watched = Watched { watch, documents };
            match part.hand_over(page, look, watched).await {
                Err(ScrapeError::Moved(why)) => self.moved(watch, &why)?,
                handed => return handed,
            }
        }
    }

    /// Re-reads `look`'s document with visible frames inlined
    /// ([`LivePage::framed_html`]) within the step's traffic, keeping the
    /// judgement unchanged (only the main document is judged). Frames not read
    /// by [`ready::watch_until`] keep their original `srcdoc`. An unresponsive
    /// main thread fails ([`Failing::Stuck`]); navigation away is
    /// [`ScrapeError::Moved`].
    async fn framed<T: Part>(
        &self,
        part: &T,
        page: &T::Page,
        watch: &Watch,
        documents: Documents,
        look: &mut Look,
    ) -> Result<(), ScrapeError> {
        let ctx = self.ctx;
        let most = usize::try_from(ctx.job.traffic_left_bytes).unwrap_or(usize::MAX);
        part.before_read();
        let framed = tokio::time::timeout_at(
            ctx.deadline,
            page.framed_html(most, ready::watch_until(ctx.deadline)),
        )
        .await
        .map_err(|_| part.failure(Failing::Stuck))??;
        documents.held(page, watch).await?;
        if let Some(html) = framed {
            look.judged.held.chunks = vec![html];
        }
        Ok(())
    }

    /// When a read of the page has to be answered by: its time to become
    /// ready, or now when that is past, and [`ready::READ_TIME`] more, within
    /// the step's.
    fn read_by(&self, watch: &Watch) -> Instant {
        self.ctx
            .deadline
            .min(watch.time_up_at().max(Instant::now()) + ready::READ_TIME)
    }

    /// The page went to another document while it was read (`why`): what
    /// was read is dropped and the watch waits for the new document, with
    /// its own time, unless the step's time to watch the page is up. A
    /// renderer's page is not watched on ([`ScrapeError::Moved`]).
    fn moved(&self, watch: &mut Watch, why: &str) -> Result<(), ScrapeError> {
        if watch.rendered() {
            return Err(ScrapeError::Moved(why.to_string()));
        }
        if Instant::now() >= ready::watch_until(self.ctx.deadline) {
            return Err(moved_out_of_time());
        }
        tracing::debug!(url = %self.ctx.url(), %why, "the page went to another document while it was read");
        watch.moved(Instant::now());
        Ok(())
    }

    /// Whether a solver unit is still to act on the check the page shows.
    fn solves(&self, look: &Look, done: &Done) -> bool {
        look.check()
            .is_some_and(|check| self.acting.solves(check, done, self.ctx.may_ask_outside()))
    }

    /// Reads and fully judges the page as it is now: HTML as a drawn document
    /// (with [`DRAWING`] for laid-out pages), plus measurements and unserved
    /// own requests when `live` (session steps only wait for the session). The
    /// whole read must answer within [`ready::READ_TIME`] past the page's time
    /// or it fails ([`Failing::Stuck`]). Navigation away is
    /// [`ScrapeError::Moved`]; any failed part of the read, or an unjudgeable
    /// page ([`crate::judge::Unjudged`]), fails it.
    async fn look<T: Part>(
        &self,
        part: &T,
        page: &T::Page,
        watch: &mut Watch,
        live: bool,
        documents: Documents,
    ) -> Result<Look, ScrapeError> {
        let ctx = self.ctx;
        let bound = self.read_by(watch);
        part.before_read();
        let drawing = if watch.laid_out() { DRAWING } else { "null" };
        let read = async {
            let (html, drawing) = page.html(drawing).await?;
            let reply = part.reply(page).await;
            let own_requests = if live {
                watch.own_requests(page, bound).await
            } else {
                Ok(Vec::new())
            };
            documents.held(page, watch).await?;
            Ok::<_, ScrapeError>((html, drawing, reply, own_requests))
        };
        let (html, drawing, reply, own_requests) = tokio::time::timeout_at(bound, read)
            .await
            .map_err(|_| part.failure(Failing::Stuck))??;
        let DocumentResponse {
            status,
            mut headers,
            url: final_url,
        } = reply?;
        let own_requests = own_requests?;
        let drawing = serde_json::from_value(drawing).map_err(|e| {
            ScrapeError::engine("read drawing", format!("not the probe's drawing: {e}"))
        })?;
        headers.remove(CONTENT_LENGTH);
        headers.remove(CONTENT_ENCODING);
        let judged = self
            .judge
            .drawn(
                Reply {
                    status,
                    headers: &headers,
                    asked_url: ctx.url(),
                    final_url: &final_url,
                },
                html,
                live.then(|| watch.measurements(Instant::now())),
                &own_requests,
                drawing,
            )
            .await?;
        ctx.notes.shows(watch.documents());
        ctx.notes.judged(judged.held.judgement.as_ref());
        watch.judged(status, judged.held.judgement.as_ref());
        Ok(Look {
            final_url,
            status,
            headers,
            judged,
            no_document: watch.error_page(),
        })
    }

    /// Take the `stride` of the page's `walk` within the page's time to
    /// become ready, the page watched through its events
    /// ([`ready::Sight`]: what the walk sees of it); whether the walk did
    /// something on the page, which is then waited for again. The walk is
    /// for what the page loads only once scrolled to: one cut short by that
    /// time leaves the page where it is, judged as it is next; one the page
    /// went to another document under ([`PageError::Moved`]) is done with the
    /// page; one the tool failed on otherwise fails the step.
    async fn walking<P: Driven + ?Sized>(
        &self,
        page: &P,
        (events, watch): (&mut PageEvents, &mut Watch),
        walk: &mut Walk,
        stride: Stride,
    ) -> Result<bool, ScrapeError> {
        let until = ready::watch_until(self.ctx.deadline).min(watch.time_up_at());
        let rules = self.judge.set();
        let mut sight = ready::Sight::new(watch, events, &rules);
        let walked = tokio::time::timeout_at(until, async {
            match stride {
                // A walk down that moved nothing (a page its view shows
                // whole) left the page at rest as it was: what the walk
                // does at rest follows at once.
                Stride::Down => {
                    walk.down(page.seen(), Some(&mut sight)).await?;
                    if walk.moved() {
                        Ok(true)
                    } else {
                        walk.at_rest(page.seen(), &mut sight).await
                    }
                }
                Stride::AtRest => walk.at_rest(page.seen(), &mut sight).await,
                Stride::Back => walk.back(page.seen()).await.map(|()| false),
            }
        })
        .await;
        match &walked {
            Ok(Err(PageError::Moved(why))) => {
                tracing::debug!(url = %self.ctx.url(), %why, ?stride, "the page went to another document under the walk");
            }
            Ok(Err(err)) => {
                return Err(ScrapeError::engine(
                    format!("the walk ({stride:?})"),
                    err.clone(),
                ));
            }
            _ => {}
        }
        Ok(match walked {
            Ok(Ok(did)) => did,
            // The walk down cut short did something when it moved the
            // window.
            _ if stride == Stride::Down => walk.moved(),
            Ok(Err(_)) => false,
            Err(_) => true,
        })
    }

    /// Watch the page until it is ready by what its step is for (`load`),
    /// and judge it then, the document it shows, the page's times and its
    /// requests noted in the step's record after.
    async fn wait_ready<T: Part>(
        &self,
        part: &T,
        page: &T::Page,
        watched: (&mut PageEvents, &mut Watch, Documents),
        load: Load,
        done: &Done,
        acted_on: bool,
    ) -> Result<(Look, Moment), ScrapeError> {
        let waited = self
            .waiting(
                part,
                page,
                (&mut *watched.0, &mut *watched.1, watched.2),
                load,
                done,
                acted_on,
            )
            .await;
        self.ctx.notes.shows(watched.1.documents());
        self.ctx.notes.watched(watched.1.times(self.started));
        self.ctx.notes.requests(self.policy.requests());
        waited
    }

    /// Judges each document once parsed: withheld ends the wait; a
    /// self-clearing challenge is waited on within the readiness time and
    /// re-judged on change, unless a unit is still to act (`done`) or a unit's
    /// answer came back on a new document. Session steps end at the first
    /// parsed non-challenge document, or at rest once `acted_on`. Otherwise
    /// the page is judged at rest or when its time is up (renderers only
    /// then). Looks of a document the page left (`moved`) or invalidated by
    /// released unit scripts (`let_go`) are dropped and watching continues.
    /// Returns the look and when it was taken.
    async fn waiting<T: Part>(
        &self,
        part: &T,
        page: &T::Page,
        (events, watch, documents): (&mut PageEvents, &mut Watch, Documents),
        load: Load,
        done: &Done,
        acted_on: bool,
    ) -> Result<(Look, Moment), ScrapeError> {
        let rules = self.judge.set();
        let reads_loading = !watch.rendered();
        let mut challenged_since: Option<Instant> = None;
        let watched = watch.documents();
        loop {
            let until = ready::watch_until(self.ctx.deadline);
            let want = Want {
                rest: (load.ready || acted_on) && challenged_since.is_none(),
                changes: challenged_since.is_some(),
            };
            let moment = watch.wait(page, events, &rules, want, until).await;
            match moment {
                // The first document's error page is the reply the
                // navigation already judged (an empty 404, say); a later
                // one is a document the page went to and got nothing to show for.
                Moment::Committed { error_page: true } if watch.documents() > 1 => {
                    return Err(went_to(part, self.judge, watch));
                }
                // The step's document came (`EngineNotes::document_came`).
                Moment::Committed { .. } => {
                    self.ctx.notes.document_came();
                    continue;
                }
                Moment::KeptNavigating => return Err(watch.kept_navigating()),
                Moment::Gone => return Err(part.failure(Failing::Gone)),
                Moment::Failed => return Err(watch.failure()),
                Moment::DomContentLoaded | Moment::Changed if !reads_loading => continue,
                Moment::DomContentLoaded
                | Moment::Changed
                | Moment::Rest
                | Moment::TimeUp
                | Moment::Until => {}
            }
            let look = match self.look(part, page, watch, load.ready, documents).await {
                // The document it goes to is a page of its own.
                Err(ScrapeError::Moved(why)) => {
                    self.moved(watch, &why)?;
                    challenged_since = None;
                    continue;
                }
                look => look?,
            };
            if !reads_loading {
                return Ok((look, moment));
            }
            // What the units' scripts hold of the document goes on as the
            // page made it, but what a unit still to act on the check it
            // shows holds; the page goes on from what went: it is watched
            // on, to the document it goes to. Read of the page as the look
            // is, by the same time.
            let went = tokio::time::timeout_at(
                self.read_by(watch),
                self.acting.let_go(page.seen(), look.check(), done),
            )
            .await
            .map_err(|_| part.failure(Failing::Stuck))?;
            if went {
                challenged_since = None;
                continue;
            }
            let last = matches!(moment, Moment::Rest | Moment::TimeUp | Moment::Until);
            if look.waits_out() && !self.solves(&look, done) {
                let answered = look.check().is_some_and(|check| done.answered(check));
                let came_back = watch.documents() > watched && answered;
                if came_back || matches!(moment, Moment::TimeUp | Moment::Until) {
                    return Ok((look, moment));
                }
                challenged_since.get_or_insert_with(Instant::now);
                continue;
            }
            challenged_since = None;
            let parsed = moment == Moment::DomContentLoaded;
            if look.withheld() || last || (!load.ready && parsed) {
                return Ok((look, moment));
            }
        }
    }
}
