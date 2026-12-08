//! The one driver of a live page, browser or renderer ([`Drive`]): watch
//! until ready ([`crate::engine::ready`]), read and judge, act, judge again
//! after each act, and hand over. Engines supply only their part
//! ([`Part`]): the document's reply, what page failures mean, pre-read work
//! and the hand-over form. Every page is set up the same way first
//! ([`Drive::prepare`]: session localStorage, probe and tool scripts in the
//! isolated world, request policy, document counting).
//!
//! Readiness: watched from commit, judged in full once parsed (challenge,
//! withheld), and taken when the judge's readiness statement holds. A page
//! a step delivers still incomplete at its time limit fails the step as not
//! whole there, nothing more done on it; so does one whose read then is not
//! answered while the judge's readiness statement, on what its watch
//! measured, still finds it loading. One measured ready that answers no read
//! is its engine's ([`Failing::Stuck`]). Reads always cover the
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
//!   are read once ready or out of time, and challenges are never waited out.
//!   Each read goes through the engine's part ([`Part::read`]: a renderer's
//!   cuts what is on its way and holds what the page asks until the read is
//!   answered), which is told when the page goes on after it ([`Part::goes_on`]:
//!   what was held goes then).
//! * A renderer page that navigates mid-read is [`ScrapeError::Moved`]
//!   (sent on to a heavy scraper).
//! * Layout-dependent work is only done when laid out ([`Watch::laid_out`]).

mod load;
mod look;
mod part;
mod wait;

use std::sync::Arc;

use crate::actions::{
    Act, Acting, Done, Outside, PageError, Requested, Requesting, Seen, Snapshots, WALK_SCREENS,
    Walk,
};
use crate::engine::live::{LivePage, PageEvent, PageEvents};
use crate::interfaces::helpers::Exit;
use crate::interfaces::{FetchContext, ScrapeError};
use crate::judge::{Judge, Runs, outcome};
use futures::StreamExt;
use nr_shared::model::{Blame, Failure, FailureReason, Verb, WaitedOn};
use tokio::time::Instant;

pub(crate) use self::load::Load;
pub(crate) use self::part::{Documents, Driven, Failing, Look, Part, Watched};
use self::wait::Stride;
use super::local_storage::LocalStorage;
use super::ready::{self, Moment, Watch, probe_script};
use super::requests::PagePolicy;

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
    /// The page's tool gives the elements of a shadow tree that tree's style rules alone, as a
    /// browser does (`Renderer::scopes_styles`): told to its probe.
    pub scoped: bool,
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
    /// request policy, its first DOMContentLoaded told the step's notes as
    /// its document parsed (`EngineNotes::document_parsed`), and the
    /// documents it committed counted.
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
        page.add_world_script(&probe_script(&self.judge.probe(), runs, self.scoped))
            .await?;
        for script in scripts {
            page.add_world_script(script).await?;
        }
        let notes = self.ctx.notes.clone();
        let events = self
            .policy
            .events(tell(page.events().await?))
            .inspect(move |event| {
                if matches!(event, PageEvent::DomContentLoaded) {
                    notes.document_parsed();
                }
            })
            .boxed();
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
        // The step's own actions run once (a step that delivers the page:
        // any other runs none). A user's step whose request gives no actions
        // has each document the page shows walked down once it is ready; one
        // with actions is walked only by its own `scroll`, a step that
        // delivers no page never, a page its tool does not lay out never.
        let mut progress = Progress::new(
            load.delivers_page && !ctx.actions().is_empty(),
            load.delivers_page && ctx.actions().is_empty() && watch.laid_out(),
        );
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
                    &progress.done,
                    progress.acted_on,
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
                    && let Some(mut walked) = progress.walk_back(watch.documents())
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
                            &mut progress.done,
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
                    // The page a `judge` waited for is not whole: it goes as a page so judged
                    // goes once nothing is done on it.
                    Act::Nothing if progress.judging && look.judgement().is_some() => break,
                    Act::Nothing if progress.requests() => {
                        part.goes_on();
                        let mut sight = ready::Sight::new(watch, events, &rules);
                        let running = progress.running(|| {
                            // Each capture reads the page as its hand-over does.
                            let most =
                                usize::try_from(ctx.job.traffic_left_bytes).unwrap_or(usize::MAX);
                            let snapshots = Snapshots::new(most, ready::watch_until(ctx.deadline));
                            Requested::new(
                                ctx.actions(),
                                ctx.site_actions(),
                                snapshots,
                                self.policy.clone(),
                            )
                        });
                        let stopped = self
                            .acting
                            .request(page.acted(), &mut sight, running, ctx.deadline)
                            .await?;
                        // At a `judge` the page is waited for and judged as after anything done
                        // on it, and the actions go on once it is whole.
                        if let Some(done) = progress.stopped(stopped) {
                            let (snapshots, loops) = done.into_taken();
                            ctx.notes.took(snapshots, loops);
                        }
                    }
                    // The document is walked down once it is ready, and
                    // at each moment it is at rest after, the walk does
                    // what it does then (walks on, brings the loaders in
                    // the view back, looks back), until it does nothing.
                    Act::Nothing if progress.walks(watch.documents(), &moment) => {
                        let (stride, walked) = progress.stride(watch.documents());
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
                        if !self
                            .acting
                            .solves(&check, &progress.done, ctx.may_ask_outside())
                        {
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
                progress.acted_on = true;
                part.goes_on();
                (look, moment) = self
                    .wait_ready(
                        part,
                        &*page,
                        (events, watch, documents),
                        load,
                        &progress.done,
                        progress.acted_on,
                    )
                    .await?;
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
            if load.delivers_page && outcome::delivered(look.status, look.judgement()) {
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
                handed => {
                    // The step's actions stopped at a `judge` whose page was not whole: what
                    // they took is the step's.
                    if let Some(stopped) = progress.requested.take() {
                        let (snapshots, loops) = stopped.into_taken();
                        ctx.notes.took(snapshots, loops);
                    }
                    return handed;
                }
            }
        }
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
}

/// What was done on a page in its step, whatever documents it goes to (a
/// solver unit acts once, the step's actions run once, each document is
/// walked once), and what is still to be done.
struct Progress<'r> {
    /// The programs and solver units done on the page.
    done: Done,
    /// The step's own actions ran, or it runs none.
    acted: bool,
    /// The step's actions as they run, from the first time they run until
    /// they are done: a `judge` among them stops them, and they go on from
    /// there once the page is ready and judged whole.
    requested: Option<Requested<'r>>,
    /// The step's actions stopped at a `judge`, the page judged since not
    /// yet seen whole.
    judging: bool,
    /// Something was done on the page since it was first watched.
    acted_on: bool,
    /// Each document the page shows is walked ([`Walk`]).
    walks: bool,
    /// The walk of the document the page shows, by the watch's count of its
    /// documents.
    walk: Option<(u32, Walk)>,
}

impl<'r> Progress<'r> {
    /// A page whose step runs actions of its own (`acts`), and whose
    /// documents are each walked (`walks`).
    fn new(acts: bool, walks: bool) -> Self {
        Self {
            done: Done::default(),
            acted: !acts,
            requested: None,
            judging: false,
            acted_on: false,
            walks,
            walk: None,
        }
    }

    /// The step's own actions are still to run, or to go on.
    fn requests(&self) -> bool {
        !self.acted
    }

    /// The step's actions as they run: made (`make`) the first time.
    fn running(&mut self, make: impl FnOnce() -> Requested<'r>) -> &mut Requested<'r> {
        self.requested.get_or_insert_with(make)
    }

    /// The step's actions stopped as `stopped` says: at a `judge`, the page
    /// is judged before they go on; done, they ran, and what they took is
    /// given back.
    fn stopped(&mut self, stopped: Requesting) -> Option<Requested<'r>> {
        self.judging = stopped == Requesting::Judge;
        if stopped != Requesting::Done {
            return None;
        }
        let done = self.requested.take()?;
        self.acted = true;
        Some(done)
    }

    /// The page showing its `document`th document is walked at this
    /// `moment`: once the document is ready, and at each moment it is at
    /// rest after.
    fn walks(&self, document: u32, moment: &Moment) -> bool {
        self.walks
            && (*moment == Moment::Rest
                || self
                    .walk
                    .as_ref()
                    .is_none_or(|(walked, _)| *walked != document))
    }

    /// The stride the walk of the `document`th document takes now: down,
    /// a new walk, the first time; what it does at rest after.
    fn stride(&mut self, document: u32) -> (Stride, &mut Walk) {
        let stride = match &self.walk {
            Some((walked, _)) if *walked == document => Stride::AtRest,
            _ => {
                self.walk = Some((document, Walk::new(WALK_SCREENS)));
                Stride::Down
            }
        };
        let (_, walk) = self.walk.as_mut().expect("the document's walk");
        (stride, walk)
    }

    /// The walk, given up: the one of the `document`th document, to be taken
    /// back; any other is dropped.
    fn walk_back(&mut self, document: u32) -> Option<Walk> {
        self.walk
            .take()
            .filter(|(walked, _)| *walked == document)
            .map(|(_, walk)| walk)
    }
}
