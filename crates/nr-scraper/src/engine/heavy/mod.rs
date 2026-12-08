//! The standard heavy engine.

mod browser;
mod measure;
mod page;
mod sizes;

#[cfg(test)]
#[path = "../../../tests/unit/engine/heavy/mod.rs"]
mod tests;

use std::sync::Arc;

use crate::actions::Solvers;
use crate::content::{CONTENT, Content, Shown, kinds};
use crate::judge::{Judgement, PageScripts, Runs, outcome};
use async_trait::async_trait;
use cdp_pilot::Commit;
use futures::StreamExt;
use nr_shared::error::chain;
use nr_shared::machine::Capacity;
use nr_shared::model::{
    EngineClass, Failure, FailureReason, Feature, FormatSpec, Route, WaitedOn, WarmKey,
};
use nr_shared::producer::Declaration;
use nr_shared::registry::Changes;
use tokio::sync::watch;
use tokio::time::Instant;

pub use self::browser::{Browser, BrowserPage, HeavyBrowser, OnBrowserLost, SCREENSHOT};
use self::measure::{Measurements, Pending};
pub use self::page::{Browsing, HeavyPage};
pub use self::sizes::HeavySizes;
use self::sizes::{WARM_IDLE, WARM_MOST_USES};
use super::cdp::navigate::{self, net_kind};
use super::drive::{Drive, Failing, Load, Look, Part, Watched};
use super::page::join;
use super::ready::watch_until;
use super::requests::PagePolicy;
use super::sheets::{self, AsLoaded};
use super::{Equipment, FetchedPage, OutputFile, Release, ScrapeEngine};
use crate::engine::live::{DocumentResponse, LivePage};
use crate::engine::requests::RequestPolicy;
use crate::interfaces::bundle::{AskedHints, SessionCapture};
use crate::interfaces::helpers::AbortOnDrop;
use crate::interfaces::tool::{NoSetup, PageSetup};
use crate::interfaces::{FetchContext, NetError, ScrapeError};
use crate::warm::{WarmLimits, WarmPool, spawn_sweeper};

/// The standard heavy engine (see the module), driving the one browser `B`.
pub struct HeavyEngine<B: Browser> {
    sizes: HeavySizes,
    browser: Arc<B>,
    measurements: Measurements<B>,
    setup: Box<dyn PageSetup<B::Page>>,
    solvers: Solvers,
    parked: Arc<WarmPool<Parked<B::Page>>>,
    /// The parked pages' sweeper, and what keeps them within the room the open pages leave.
    _parking: Option<(AbortOnDrop<()>, AbortOnDrop<()>)>,
}

impl<B: Browser> std::fmt::Debug for HeavyEngine<B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeavyEngine")
            .field("sizes", &self.sizes)
            .field("solvers", &self.solvers)
            .finish_non_exhaustive()
    }
}

/// A page parked, with what it learned of the scripts it loaded, kept for its whole life.
struct Parked<P> {
    page: P,
    scripts: Arc<PageScripts>,
}

/// A rendered step and whether it ended on a challenge.
struct Rendered {
    page: FetchedPage,
    challenged: bool,
}

/// The page's document arrived, so a page that answers nothing is the page's own doing, not the way
/// to it.
fn stuck() -> ScrapeError {
    Failure::new(
        FailureReason::Timeout,
        "the page responded to nothing past its time to become ready: its main thread is stuck",
    )
    .waiting_on(WaitedOn::Site)
    .into()
}

/// Heavy, a real browser: proxy, session (cookies, storage) and rendering, plus warm pages when
/// parking is enabled (the action verbs its pages run are the browser's: [`Declaration::acting`]).
fn declaration(warm_pages: bool, browser: Vec<FormatSpec>) -> Declaration {
    let mut features = vec![Feature::Proxy, Feature::Session, Feature::Render];
    if warm_pages {
        features.push(Feature::WarmPages);
    }
    let mut outputs = vec![CONTENT];
    outputs.extend(browser.into_iter().filter(|f| f.format != CONTENT.format));
    Declaration::scraper(
        EngineClass::Heavy,
        features,
        kinds(EngineClass::Heavy),
        outputs,
    )
}

impl<B: Browser> HeavyEngine<B> {
    /// Assemble a heavy scraper, with the pages and steps `sizes` gives it.
    pub fn new(sizes: HeavySizes, browser: impl FnOnce(OnBrowserLost) -> B) -> Self {
        let limits = WarmLimits {
            max_parked: sizes.for_steps().saturating_sub(sizes.pages.current()),
            idle_ttl: WARM_IDLE,
            max_uses: WARM_MOST_USES,
        };
        // Dropping a page disposes it in the background.
        let parked = Arc::new(WarmPool::new(limits, drop::<Parked<B::Page>>));
        let pool = Arc::downgrade(&parked);
        // A replaced browser takes its parked pages with it.
        let browser = Arc::new(browser(Arc::new(move |generation| {
            if let Some(pool) = pool.upgrade() {
                pool.retire(generation);
            }
        })));
        let parking = parks(&sizes).then(|| {
            (
                AbortOnDrop(spawn_sweeper(Arc::downgrade(&parked))),
                AbortOnDrop(tokio::spawn(within_room(
                    Arc::downgrade(&parked),
                    sizes.pages.changes(),
                    sizes.for_steps(),
                ))),
            )
        });
        Self {
            measurements: Measurements::new(browser.clone()),
            browser,
            setup: Box::new(NoSetup),
            solvers: Solvers::none(),
            parked,
            _parking: parking,
            sizes,
        }
    }

    /// What is done to every new page before it navigates (`setup`).
    #[must_use]
    pub fn with_setup(mut self, setup: impl PageSetup<B::Page>) -> Self {
        self.setup = Box::new(setup);
        self
    }

    /// The solver units its pages' checks go to (the base has none: [`crate::actions::Solvers`]).
    #[must_use]
    pub fn with_solvers(mut self, solvers: Solvers) -> Self {
        self.solvers = solvers;
        self
    }

    /// A parked page for the step's site and exit on the live browser, if any.
    fn take_parked(&self, ctx: &FetchContext, generation: u64) -> Option<(Parked<B::Page>, u32)> {
        let lease = self.parked.take(&ctx.job.site.origin, ctx.proxy())?;
        (lease.generation == generation).then_some((lease.value, lease.uses))
    }

    /// Hand the document to the runtime, the page holding its place among the open pages until its
    /// context is gone or it is parked with its `scripts` ([`BrowserPage::hold`]).
    fn finish(
        &self,
        rendered: Rendered,
        page: B::Page,
        scripts: Arc<PageScripts>,
        key: WarmKey,
        uses: u32,
        carried_session: bool,
    ) -> FetchedPage {
        let Rendered {
            page: mut fetched,
            challenged,
        } = rendered;
        let pool = self.parked.clone();
        let enabled = parks(&self.sizes) && !carried_session;
        fetched.release = Some(Release::new(move |ok| {
            if !(ok && enabled && !challenged) {
                return drop(page);
            }
            let mut page = page;
            tokio::spawn(async move {
                if page.idle().await {
                    let generation = page.generation();
                    page.vacate();
                    pool.park(key, Parked { page, scripts }, uses + 1, generation);
                }
            });
        }));
        fetched
    }

    /// The session the step captures.
    async fn capture(
        page: &mut B::Page,
        asked: AskedHints,
        identity: Pending,
    ) -> Result<SessionCapture, ScrapeError> {
        let identity = identity.await.map_err(|err| {
            Failure::new(
                FailureReason::Engine,
                format!("the browser's identity is not measured, so it captures no session: {err}"),
            )
        })?;
        let state = page.session_state().await?;
        Ok(SessionCapture {
            identity: (*identity).clone(),
            asked_hints: asked.recorded(),
            state,
        })
    }

    /// Set the page up for the step, send it to the step's document and drive it until it is handed
    /// over (`drive`), judging and acting by `equipment`.
    async fn render(
        &self,
        ctx: &FetchContext,
        equipment: &Equipment,
        page: &mut B::Page,
        started: Instant,
        identity: Pending,
        policy: &Arc<PagePolicy>,
    ) -> Result<Rendered, ScrapeError> {
        if let Some(session) = &ctx.session {
            page.apply_session(session, ctx.clock).await?;
            ctx.notes.applied_session();
        }
        let drive = Drive {
            ctx,
            judge: &equipment.judge,
            acting: &equipment.acting,
            can: self.browser.acts(),
            scoped: true,
            policy,
            started,
        };
        let prepared = drive
            .prepare(
                page,
                Runs::Browser,
                self.solvers.document_scripts(),
                |told| told,
            )
            .await?;
        // The step's document came once the browser recorded its reply
        // (`EngineNotes::document_came`), whatever it makes of it. Until then it stands at its exit
        // while its proxy opens the way to the site.
        let watch = page.watch_way(ctx.url(), &ctx.notes);
        let went = page.goto(ctx.url(), ctx.deadline).await;
        drop(watch);
        let commit = match went {
            Ok(commit) => commit,
            // A download: the browser gave its navigation up itself once its reply was recorded.
            Err(err) if navigate::aborted(&err) => {
                return match page.response().await? {
                    Some(reply) => {
                        ctx.notes.document_came();
                        let mut downloaded = unshown(reply);
                        downloaded.page.unshown = true;
                        Ok(downloaded)
                    }
                    None => Err(err),
                };
            }
            Err(err) => return Err(err),
        };
        if let Some(reply) = page.response().await? {
            ctx.notes.document_came();
            // What the browser makes of a reply it shows is by its kind. Its own error page in the
            // reply's place shows none of it: the page is driven on, which reads what failed as
            // of any document it goes to.
            if commit == Commit::Document {
                let content = Content::of_headers(&reply.headers);
                match content.kind.shown() {
                    Shown::Page => {}
                    Shown::Sent => return self.sent(ctx, page, reply, content, identity).await,
                    Shown::NotAPage => return Ok(unshown(reply)),
                }
            }
        }
        let part = HeavyPart {
            engine: self,
            ctx,
            identity,
            policy,
        };
        drive.drive(&part, page, prepared).await
    }

    /// Hand over a reply the browser shows with its own bytes.
    async fn sent(
        &self,
        ctx: &FetchContext,
        page: &mut B::Page,
        reply: DocumentResponse,
        content: Content,
        identity: Pending,
    ) -> Result<Rendered, ScrapeError> {
        let committed = Instant::now();
        let body = page.sent_body().await?;
        // Taken as it was sent, which nothing parses: its document is whole at its body's end.
        ctx.notes.document_parsed();
        let session = Self::session(ctx, page, identity, &reply.url, &reply.headers).await?;
        let mut fetched = FetchedPage::streaming(
            reply.status,
            reply.headers,
            reply.url,
            content,
            futures::stream::once(std::future::ready(Ok(body))).boxed(),
            committed,
        );
        fetched.session = session;
        Ok(Rendered {
            page: fetched,
            challenged: false,
        })
    }

    /// The session the step captures, when it asks for one, or why it could not be.
    async fn session(
        ctx: &FetchContext,
        page: &mut B::Page,
        identity: Pending,
        final_url: &str,
        headers: &http::HeaderMap,
    ) -> Result<Option<Result<SessionCapture, ScrapeError>>, ScrapeError> {
        if !ctx.job.capture_session {
            return Ok(None);
        }
        let asked = match &ctx.session {
            Some(session) => AskedHints::from(&session.manifest.asked_hints),
            None => AskedHints::default(),
        };
        asked.observe(final_url, headers);
        match Self::capture(page, asked, identity).await {
            Err(moved @ ScrapeError::Moved(_)) => Err(moved),
            captured => Ok(Some(captured)),
        }
    }
}

/// Whether pages are parked: the steps' room holds more than the one page always open.
fn parks(sizes: &HeavySizes) -> bool {
    sizes.for_steps() > 1
}

/// Keep the parked pages of `pool` within the room the open pages leave, each time their capacity
/// moves, until the pool is gone.
async fn within_room<T: Send + 'static>(
    pool: std::sync::Weak<WarmPool<T>>,
    mut open: watch::Receiver<usize>,
    room: usize,
) {
    while open.changed().await.is_ok() {
        let Some(pool) = pool.upgrade() else { return };
        let open = *open.borrow_and_update();
        pool.set_most_parked(room.saturating_sub(open));
    }
}

/// A reply the browser does not show as a page, handed over unread.
fn unshown(reply: DocumentResponse) -> Rendered {
    let content = Content::of_headers(&reply.headers);
    Rendered {
        page: FetchedPage::streaming(
            reply.status,
            reply.headers,
            reply.url,
            content,
            futures::stream::empty().boxed(),
            Instant::now(),
        ),
        challenged: false,
    }
}

/// What is the heavy engine's own in driving its page (`drive::Part`).
struct HeavyPart<'a, B: Browser> {
    engine: &'a HeavyEngine<B>,
    ctx: &'a FetchContext,
    /// Who the browser is, for the session the step captures.
    identity: Pending,
    /// The page's request policy, which heard what its style sheets came to.
    policy: &'a Arc<PagePolicy>,
}

#[async_trait]
impl<B: Browser> Part for HeavyPart<'_, B> {
    type Page = B::Page;
    type Handed = Rendered;

    /// The response the browser recorded for the page's document; one it did not record is no
    /// reply.
    async fn reply(&self, page: &B::Page) -> Result<DocumentResponse, ScrapeError> {
        let response = page.response().await?.ok_or_else(|| {
            ScrapeError::from(Failure::new(
                FailureReason::Engine,
                "the browser recorded no response for the page's document",
            ))
        })?;
        let url = page
            .url()
            .await?
            .ok_or_else(|| ScrapeError::engine("read address", "the page has no address"))?;
        Ok(DocumentResponse { url, ..response })
    }

    fn failure(&self, failing: Failing) -> ScrapeError {
        match failing {
            Failing::Stuck => stuck(),
            Failing::Gone => ScrapeError::engine("page", "the page went away"),
            // A document that failed on its way, whatever reply had come.
            Failing::ErrorPage(failure) => {
                let message =
                    "the page went to a document the browser showed its own error page for";
                match failure {
                    // What broke, as the browser's own error says, with the document's address and
                    // the status of the reply it got; one the browser gave up itself is the
                    // engine's.
                    Some(failure) => match net_kind(&failure.error) {
                        Some(kind) => ScrapeError::network_from(kind, message, failure),
                        None => ScrapeError::engine(message, failure),
                    },
                    None => ScrapeError::network(NetError::Protocol, message),
                }
            }
        }
    }

    /// Hand the page over as `look` judged it, with what the browser makes of it and the session it
    /// captures, all of the document `look` was read of.
    async fn hand_over(
        &self,
        page: &mut B::Page,
        look: Look,
        watched: Watched<'_>,
    ) -> Result<Rendered, ScrapeError> {
        let ctx = self.ctx;
        // What the browser makes of the page is made only of one a step for the page delivers
        // (`crate::judge::outcome`).
        let mut files = Vec::new();
        let delivered = outcome::delivered(look.status, look.judgement());
        for spec in self.engine.browser.outputs() {
            if delivered && ctx.wants_file(&spec.format) {
                let data = match page.output(&spec.format, watch_until(ctx.deadline)).await {
                    Ok(data) => data,
                    Err(err) => {
                        // What the page's document went away under is of no one document.
                        watched.held(page).await?;
                        return Err(err);
                    }
                };
                files.push(OutputFile {
                    data,
                    format: spec.format,
                });
            }
        }
        let session = HeavyEngine::<B>::session(
            ctx,
            page,
            self.identity.clone(),
            &look.final_url,
            &look.headers,
        )
        .await?;
        // The style sheets the page links to, as the browser loaded them, for the parses that
        // read how it looks.
        let sheets = if delivered && ctx.job.sheets {
            let source = AsLoaded {
                loaded: self.policy.loaded_sheets(),
                page: Some(&*page),
            };
            let html = join(look.judged.held.chunks.clone());
            sheets::read(ctx, html, Some("utf-8"), &look.final_url, &source).await
        } else {
            Vec::new()
        };
        watched.held(page).await?;

        // The page goes on to the runtime as it was last judged, with that judgement.
        let challenged = look.judgement().is_some_and(Judgement::is_challenge);
        let mut fetched = FetchedPage::judged(
            look.status,
            look.headers,
            look.final_url,
            look.judged,
            watched.committed()?,
        );
        fetched.files = files;
        fetched.session = session;
        fetched.sheets = sheets;
        Ok(Rendered {
            page: fetched,
            challenged,
        })
    }
}

#[async_trait]
impl<B: Browser> ScrapeEngine for HeavyEngine<B> {
    fn declaration(&self) -> Declaration {
        declaration(parks(&self.sizes), self.browser.outputs()).acting(self.browser.acts())
    }

    fn concurrency(&self) -> Capacity {
        self.sizes.steps.clone()
    }

    /// The browser up, launched first by a scraper that launches it; it is measured for its first
    /// step (`measure`).
    async fn reach(&self) -> Result<(), ScrapeError> {
        self.browser.connect().await.map(|_generation| ())
    }

    fn solvers(&self) -> Solvers {
        self.solvers.clone()
    }

    fn warm(&self) -> Vec<WarmKey> {
        self.parked.keys()
    }

    fn warm_changes(&self) -> Changes {
        self.parked.changes()
    }

    async fn shutdown(&self) {
        let pages = self.parked.drain();
        tracing::info!(parked = pages.len(), "closing parked pages");
        futures::future::join_all(pages.into_iter().map(|parked| parked.page.close())).await;
        self.browser.close().await;
    }

    async fn fetch(
        &self,
        ctx: &FetchContext,
        equipment: &Equipment,
    ) -> Result<FetchedPage, ScrapeError> {
        let started = Instant::now();
        // The page holds its place until its context is gone or it is parked, past the step
        // (`BrowserPage::hold`, `finish`). A step waiting for a place, or for its browser to come
        // up, waits on its own scraper.
        let (place, generation) = ctx
            .notes
            .room(async {
                let place = self.sizes.pages.place().await;
                (place, self.browser.connect().await)
            })
            .await;
        let generation = generation?;
        // A browser started since the last step is measured meanwhile, by the step's deadline.
        let identity =
            self.measurements
                .of(generation, ctx.job.capture_session, ctx.deadline, ctx.clock);
        let key = ctx.warm_key();

        let load = Load::of(ctx.delivers(), ctx.loads());
        // What the page leaves out: what its kind of step does (video and audio always), and images
        // when the step wants no picture of the page.
        let pictured = self
            .browser
            .outputs()
            .iter()
            .any(|output| ctx.wants_file(&output.format));
        let unread = load.left_out(pictured);
        let policy = |scripts: &Arc<PageScripts>| {
            Arc::new(PagePolicy::browser(
                &equipment.judge,
                ctx.url(),
                unread.clone(),
                load.own_site_only,
                equipment.store.clone(),
                scripts.clone(),
            ))
        };
        let carried_session = ctx.session.is_some();
        // Only a warm route takes a parked page, and runs on none else.
        if matches!(ctx.job.route, Route::Warm { .. }) {
            let Some((Parked { mut page, scripts }, uses)) = self.take_parked(ctx, generation)
            else {
                return Err(Failure::new(
                    FailureReason::NoParkedPage,
                    format!("no page is parked on {} through its exit", key.origin),
                )
                .into());
            };
            page.hold(place);
            // A step run on a parked page is run there alone: its failure is the step's.
            ctx.notes.warm();
            let policy = policy(&scripts);
            let rendered = match page
                .prepare(
                    policy.clone() as Arc<dyn RequestPolicy>,
                    ctx.traffic.clone(),
                    ctx.deadline,
                )
                .await
            {
                Ok(()) => {
                    self.render(ctx, equipment, &mut page, started, identity, &policy)
                        .await
                }
                Err(err) => Err(err),
            };
            return match rendered {
                Ok(rendered) => {
                    tracing::debug!(origin = %key.origin, uses, "reused parked page");
                    Ok(self.finish(rendered, page, scripts, key, uses, carried_session))
                }
                Err(err) => {
                    tracing::info!(origin = %key.origin, uses, error = %chain(&err), "the step failed on a parked page");
                    Err(err)
                }
            };
        }

        let scripts = Arc::<PageScripts>::default();
        let policy = policy(&scripts);
        let mut page = self
            .browser
            .open(ctx, policy.clone() as Arc<dyn RequestPolicy>, Some(place))
            .await?;
        self.setup.set_up(&mut page, ctx).await?;
        let rendered = self
            .render(ctx, equipment, &mut page, started, identity, &policy)
            .await?;
        Ok(self.finish(rendered, page, scripts, key, 0, carried_session))
    }
}
