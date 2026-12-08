//! The one page over CDP both engines' pages are ([`CdpPage`]).

use std::time::Duration;

use crate::actions::{Area, PageError, Posts, ScreenFrame};
use async_trait::async_trait;
use bytes::Bytes;
use cdp_pilot::{
    Clip, Commit, CrossSiteFrames, DocumentResponses, Navigation, Page, ScriptId, TargetCommand,
};
use nr_shared::error::chain;
use tokio::sync::watch;
use tokio::time::Instant;

use super::context::ContextGuard;
use super::events;
use super::shot::{self, Camera};
use super::storage;
use crate::engine::live::{LivePage, PageEvents};
use crate::interfaces::ScrapeError;

/// What is a page's tool's own.
pub trait Side: Send + Sync + 'static {
    /// What a call the tool failed, doing `what`, is to the step (but one whose document the page
    /// left under it, which is [`ScrapeError::Moved`] whoever's page it is).
    fn failure(&self, what: &str, err: cdp_pilot::Error) -> ScrapeError;

    /// The responses of the main frame's documents, when the page watches them (a browser's page).
    fn documents(&self) -> Option<&DocumentResponses> {
        None
    }

    /// The POSTs the main frame's documents send to their own host, when the page follows them.
    fn posts(&self) -> Option<&cdp_pilot::Posts> {
        None
    }

    /// What a navigation the tool failed is to the step: `err`, [`cdp_pilot::Error::Timeout`] for
    /// one not committed by its bound. By default, the tool failing to `navigate`.
    fn navigation_failed(&self, err: cdp_pilot::Error) -> ScrapeError {
        self.failure("navigate", err)
    }

    /// The tool committed its own error page in place of the document asked: `Ok` when the page is
    /// driven on so, its driver reading what failed from the page's events as of any document the
    /// page goes to (`crate::engine::drive`), else what that is to the step.
    fn error_page(&self) -> Result<(), ScrapeError> {
        Ok(())
    }
}

/// A page and its context, and its tool's side, closed as one.
pub struct CdpPage<S: Side> {
    /// The page until it is closed.
    page: Option<Page>,
    /// The context until it is disposed.
    context: Option<ContextGuard>,
    /// The tool's side until the page is closed.
    side: Option<S>,
    /// The time zone of cross-site frames, once the page has one.
    frames: Option<CrossSiteFrames>,
    /// The engine's world scripts for the current step, removed before the page serves another
    /// step.
    init_scripts: Vec<ScriptId>,
    /// The main frame's navigation while its document loads.
    navigation: Option<Navigation>,
    /// It was loaded again (`reload`) in the current step.
    reloaded: bool,
    /// Where the last pointer event sent to it put the pointer.
    pointer: std::sync::Mutex<Option<(f64, f64)>>,
}

impl<S: Side> std::fmt::Debug for CdpPage<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CdpPage")
            .field("page", &self.page)
            .field("frames", &self.frames)
            .field("init_scripts", &self.init_scripts)
            .field("navigation", &self.navigation)
            .field("reloaded", &self.reloaded)
            .finish_non_exhaustive()
    }
}

impl<S: Side> CdpPage<S> {
    /// `page` in `context`, its tool's `side`.
    pub(crate) fn new(page: Page, context: ContextGuard, side: S) -> Self {
        Self {
            page: Some(page),
            context: Some(context),
            side: Some(side),
            frames: None,
            init_scripts: Vec::new(),
            navigation: None,
            reloaded: false,
            pointer: std::sync::Mutex::new(None),
        }
    }

    /// The pointer is sent to `(x, y)`.
    fn pointed(&self, x: f64, y: f64) {
        *self
            .pointer
            .lock()
            .expect("the pointer's lock is never poisoned") = Some((x, y));
    }

    pub(crate) fn page(&self) -> &Page {
        self.page
            .as_ref()
            .expect("a page is there until it is closed")
    }

    pub(crate) fn context(&self) -> &ContextGuard {
        self.context
            .as_ref()
            .expect("a page has its context until it is closed")
    }

    pub(crate) fn context_mut(&mut self) -> &mut ContextGuard {
        self.context
            .as_mut()
            .expect("a page has its context until it is closed")
    }

    pub(crate) fn side(&self) -> &S {
        self.side
            .as_ref()
            .expect("a page has its side until it is closed")
    }

    pub(crate) fn side_mut(&mut self) -> &mut S {
        self.side
            .as_mut()
            .expect("a page has its side until it is closed")
    }

    /// What a failed call is to the step.
    pub(crate) fn failure(&self, what: &str, err: cdp_pilot::Error) -> ScrapeError {
        match err {
            cdp_pilot::Error::Moved(why) => ScrapeError::Moved(format!("{what}: {why}")),
            err => self.side().failure(what, err),
        }
    }

    /// A session's cookies not planted ([`storage::plant`]): the tool failing is the side's failure,
    /// a cookie it did not keep the engine's.
    pub(crate) fn unplanted(&self, err: storage::Unplanted) -> ScrapeError {
        match err {
            storage::Unplanted::Tool { what, err } => self.failure(what, err),
            dropped @ storage::Unplanted::Dropped { .. } => {
                ScrapeError::engine("session cookies", dropped)
            }
        }
    }

    /// The page sets off to another document: no document response or navigation of the last one is
    /// kept.
    fn new_navigation(&mut self) {
        if let Some(documents) = self.side().documents() {
            documents.reset();
        }
        self.navigation = None;
    }

    /// Navigate the main frame to `url` by `until`: the one navigation of a page, on either engine.
    /// It returns at the commit, with what was committed, the document going on loading; its
    /// tool's own error page in the document's place is as its side says ([`Side::error_page`]). A
    /// navigation that failed before it committed, or did not commit by `until`, is what its side
    /// says ([`Side::navigation_failed`]), but the forwarder's failure when the context goes out
    /// through one that failed it.
    pub(crate) async fn goto(&mut self, url: &str, until: Instant) -> Result<Commit, ScrapeError> {
        self.new_navigation();
        let started = Instant::now();
        let went = tokio::time::timeout_at(until, self.page().goto(url))
            .await
            .unwrap_or(Err(cdp_pilot::Error::Timeout));
        match went {
            Ok(navigation) => {
                let commit = navigation.commit();
                if commit == Commit::ErrorPage {
                    self.side().error_page()?;
                }
                tracing::debug!(
                    committed_ms = started.elapsed().as_millis() as u64,
                    ?commit,
                    "committed"
                );
                self.navigation = Some(navigation);
                Ok(commit)
            }
            Err(err) => Err(self
                .context()
                .forwarded()
                .and_then(|f| f.failure_for(url, started))
                .unwrap_or_else(|| match err {
                    cdp_pilot::Error::Moved(why) => ScrapeError::Moved(format!("navigate: {why}")),
                    err => self.side().navigation_failed(err),
                })),
        }
    }

    /// The current navigation's document loaded: what a reply's body is read after.
    pub(crate) async fn loaded(&mut self) -> Result<(), ScrapeError> {
        let Some(navigation) = self.navigation.as_mut() else {
            return Ok(());
        };
        let loaded = navigation.loaded().await;
        loaded.map_err(|e| self.failure("load", e))
    }

    /// Report `zone` (IANA) as the time zone of the page's documents, its cross-site frames' too.
    pub(crate) async fn set_timezone(&mut self, zone: &str) -> Result<(), ScrapeError> {
        self.page()
            .set_timezone(zone)
            .await
            .map_err(|e| self.failure("time zone", e))?;
        let command = TargetCommand::set_timezone(zone)
            .map_err(|e| self.failure("cross-site frames' time zone", e))?;
        if let Some(frames) = &self.frames {
            frames.set(command);
        } else {
            let frames = self
                .page()
                .cross_site_frames(command)
                .await
                .map_err(|e| self.failure("cross-site frames' time zone", e))?;
            self.frames = Some(frames);
        }
        Ok(())
    }

    /// The page's screenshot (`shot`), made by `until`.
    pub(crate) async fn screenshot(&self, until: Instant) -> Result<Bytes, ScrapeError> {
        shot::screenshot(self, until).await
    }

    /// Ready the page for another step, within `timeout`.
    pub(crate) async fn blank(&mut self, timeout: Duration) -> bool {
        if self.navigation.as_ref().is_some_and(|n| !n.is_over()) {
            return false;
        }
        for id in std::mem::take(&mut self.init_scripts) {
            if let Err(err) = self.page().remove_init_script(id).await {
                tracing::warn!(error = %chain(&err), "a step's world script was not removed: the page is not kept");
                return false;
            }
        }
        self.reloaded = false;
        let until = Instant::now() + timeout;
        let blank =
            async { self.goto("about:blank", until).await.is_ok() && self.loaded().await.is_ok() };
        matches!(tokio::time::timeout_at(until, blank).await, Ok(true))
    }

    /// Close the page, then dispose its context, then let its side go; return once all is done.
    pub(crate) async fn close(mut self) {
        let parts = self.parts();
        parts.close().await;
    }

    /// What is closed, taken out of the page.
    fn parts(&mut self) -> Parts<S> {
        Parts {
            page: self.page.take(),
            frames: self.frames.take(),
            context: self.context.take(),
            side: self.side.take(),
        }
    }
}

/// A page's parts, as they are closed.
struct Parts<S> {
    page: Option<Page>,
    frames: Option<CrossSiteFrames>,
    context: Option<ContextGuard>,
    side: Option<S>,
}

impl<S: Side> Parts<S> {
    /// Close the page and dispose of its context (which takes its pages with it). What the context
    /// takes of its tool's room is given back by its disposal ([`ContextGuard`]), even when this is
    /// cut short.
    async fn close(self) {
        if let Some(page) = self.page
            && let Err(err) = page.close().await
        {
            tracing::warn!(error = %chain(&err), "a page was not closed");
        }
        drop(self.frames);
        if let Some(context) = self.context {
            context.dispose().await;
        }
        drop(self.side);
    }
}

impl<S: Side> Drop for CdpPage<S> {
    fn drop(&mut self) {
        let parts = self.parts();
        if parts.page.is_none() {
            return;
        }
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => drop(rt.spawn(parts.close())),
            // Every page is made and dropped on the engine's runtime.
            Err(err) => tracing::error!(
                error = %chain(&err),
                "BUG: a page was dropped where no runtime runs: it is not closed"
            ),
        }
    }
}

#[async_trait]
impl<S: Side> LivePage for CdpPage<S> {
    async fn events(&self) -> Result<PageEvents, ScrapeError> {
        self.page()
            .events()
            .await
            .map(events::base)
            .map_err(|e| self.failure("page events", e))
    }

    async fn add_world_script(&mut self, source: &str) -> Result<(), ScrapeError> {
        let id = self
            .page()
            .add_init_script(source)
            .await
            .map_err(|e| self.failure("world script", e))?;
        self.init_scripts.push(id);
        Ok(())
    }

    async fn evaluate(&self, expression: &str) -> Result<serde_json::Value, ScrapeError> {
        self.page()
            .evaluate(expression)
            .await
            .map_err(|e| self.failure("evaluate", e))
    }

    async fn reply_body(&self, id: &str) -> Result<Bytes, ScrapeError> {
        self.page()
            .reply_body(id)
            .await
            .map_err(|e| self.failure("reply body", e))
    }

    /// The page is read with its persona in every frame or not at all.
    async fn html(&self, with: &str) -> Result<(Bytes, serde_json::Value), ScrapeError> {
        if let Some(frames) = &self.frames {
            frames
                .applied()
                .await
                .map_err(|e| ScrapeError::engine("cross-site frame's time zone", e))?;
        }
        self.page()
            .html_with::<serde_json::Value>(with)
            .await
            .map(|(html, with)| (Bytes::from(html), with))
            .map_err(|e| self.failure("read document", e))
    }

    /// The page is read with its persona in every frame or not at all.
    async fn framed_html(&self, most: usize, until: Instant) -> Result<Option<Bytes>, ScrapeError> {
        if let Some(frames) = &self.frames {
            frames
                .applied()
                .await
                .map_err(|e| ScrapeError::engine("cross-site frame's time zone", e))?;
        }
        self.page()
            .html_with_frames(most, until)
            .await
            .map(|html| html.map(Bytes::from))
            .map_err(|e| self.failure("read document with its frames", e))
    }

    async fn url(&self) -> Result<Option<String>, ScrapeError> {
        self.page()
            .url()
            .await
            .map_err(|e| self.failure("read address", e))
    }

    async fn documents(&self) -> u64 {
        self.page().documents().await
    }
}

/// What a page's screenshot is taken through.
#[async_trait]
impl<S: Side> Camera for CdpPage<S> {
    async fn run(&self, script: &str) -> Result<serde_json::Value, ScrapeError> {
        self.page()
            .evaluate(script)
            .await
            .map_err(|e| self.failure("screenshot", e))
    }

    async fn capture(&self, clip: Clip, beyond_view: bool) -> Result<Vec<u8>, ScrapeError> {
        self.page()
            .capture(clip, beyond_view)
            .await
            .map_err(|e| self.failure("screenshot", e))
    }

    async fn failed_frames(&self, attribute: &str) -> Result<Vec<String>, String> {
        self.page()
            .failed_frames(attribute)
            .await
            .map_err(|e| e.to_string())
    }
}

/// What `told` holds, made into what `of` makes of it, kept current in a task of its own until
/// either side is gone.
fn mapped<A, B>(
    mut told: watch::Receiver<A>,
    of: impl Fn(&A) -> B + Send + 'static,
) -> watch::Receiver<B>
where
    A: Send + Sync + 'static,
    B: Send + Sync + 'static,
{
    let (tell, receiver) = watch::channel(of(&told.borrow_and_update()));
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = tell.closed() => break,
                changed = told.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let made = of(&told.borrow_and_update());
                    tell.send_replace(made);
                }
            }
        }
    });
    receiver
}

/// An operation of the actions module the package failed.
fn act_error(err: cdp_pilot::Error) -> PageError {
    match err {
        cdp_pilot::Error::Script(m) | cdp_pilot::Error::Element(m) => PageError::Misfit(m),
        cdp_pilot::Error::Moved(m) => PageError::Moved(m),
        err => PageError::Tool(err.to_string()),
    }
}

/// The actions module's adaptor.
#[async_trait]
impl<S: Side> crate::actions::Page for CdpPage<S> {
    async fn type_text(&self, text: &str) -> Result<(), PageError> {
        self.page().type_text(text).await.map_err(act_error)
    }

    async fn press(&self, key: &str) -> Result<(), PageError> {
        self.page().press(key).await.map_err(act_error)
    }

    async fn wheel(&self, x: f64, y: f64, dx: f64, dy: f64) -> Result<(), PageError> {
        self.pointed(x, y);
        self.page().wheel(x, y, dx, dy).await.map_err(act_error)
    }

    fn pointer(&self) -> Option<(f64, f64)> {
        *self
            .pointer
            .lock()
            .expect("the pointer's lock is never poisoned")
    }

    async fn pointer_move(&self, x: f64, y: f64) -> Result<(), PageError> {
        self.pointed(x, y);
        self.page().mouse_move(x, y).await.map_err(act_error)
    }

    async fn pointer_down(&self, x: f64, y: f64) -> Result<(), PageError> {
        self.pointed(x, y);
        self.page().mouse_down(x, y).await.map_err(act_error)
    }

    async fn pointer_up(&self, x: f64, y: f64) -> Result<(), PageError> {
        self.pointed(x, y);
        self.page().mouse_up(x, y).await.map_err(act_error)
    }

    async fn find(&self, selector: &str, until: Instant) -> Result<Area, PageError> {
        let found = self.page().find(selector, until).await.map_err(act_error)?;
        Ok(Area {
            x: found.x,
            y: found.y,
            width: found.width,
            height: found.height,
        })
    }

    async fn screencast(&self) -> Result<watch::Receiver<Option<ScreenFrame>>, PageError> {
        let drawn = self.page().screencast().await.map_err(act_error)?;
        Ok(mapped(drawn, |frame| {
            frame.clone().map(|f| ScreenFrame {
                png: f.png,
                view_width: f.view_width,
            })
        }))
    }

    async fn wait_for(&self, selector: &str, until: Instant) -> Result<(), PageError> {
        self.page()
            .wait_for(selector, until)
            .await
            .map_err(act_error)
    }

    async fn select_option(&self, selector: &str, value: &str) -> Result<(), PageError> {
        self.page()
            .select_option(selector, value)
            .await
            .map_err(act_error)
    }

    /// Returns at the commit of the document the reload loads.
    async fn reload(&mut self) -> Result<(), PageError> {
        self.new_navigation();
        self.reloaded = true;
        self.page().reload().await.map(drop).map_err(act_error)
    }

    fn reloaded(&self) -> bool {
        self.reloaded
    }

    /// Told by a `Set-Cookie` among the headers the document's reply came with, for a page that
    /// watches its documents' responses.
    async fn document_set_cookies(&self) -> Result<bool, PageError> {
        let documents = self.side().documents().ok_or_else(|| {
            PageError::Tool("the page does not watch its documents' replies".into())
        })?;
        let response = documents
            .latest(self.page())
            .await
            .map_err(|e| PageError::Tool(format!("the document's reply could not be read: {e}")))?
            .ok_or_else(|| PageError::Tool("no reply of the page's document was heard".into()))?;
        Ok(response.headers.contains_key(http::header::SET_COOKIE))
    }

    /// Told for a page that follows them; a page that does not fails.
    async fn posts(&self) -> Result<watch::Receiver<Posts>, PageError> {
        let posts = self
            .side()
            .posts()
            .ok_or_else(|| PageError::Tool("the page does not follow its posts".into()))?;
        Ok(mapped(posts.told(), |sent| Posts {
            document: sent.document,
            sent: sent.sent,
            open: sent.open,
        }))
    }

    /// The page's one navigation ([`CdpPage::goto`]), bounded by `until`: the document it commits,
    /// its tool's own error page as much as the one asked, is the page's next.
    async fn visit(&mut self, url: &str, until: Instant) -> Result<(), PageError> {
        self.goto(url, until).await.map(drop).map_err(|e| match e {
            ScrapeError::Moved(why) => PageError::Moved(why),
            e => PageError::Tool(chain(&e).to_string()),
        })
    }

    async fn read(&self, expression: &str) -> Result<serde_json::Value, PageError> {
        self.page().evaluate(expression).await.map_err(act_error)
    }

    /// Read as the page's hand-over reads it ([`LivePage::framed_html`]), its own document alone
    /// when it holds no frame.
    async fn snapshot(&self, most: usize, until: Instant) -> Result<Bytes, PageError> {
        let read_error = |e: ScrapeError| match e {
            ScrapeError::Moved(why) => PageError::Moved(why),
            e => PageError::Tool(chain(&e).to_string()),
        };
        match LivePage::framed_html(self, most, until)
            .await
            .map_err(read_error)?
        {
            Some(html) => Ok(html),
            None => LivePage::html(self, "null")
                .await
                .map(|(html, _)| html)
                .map_err(read_error),
        }
    }
}
