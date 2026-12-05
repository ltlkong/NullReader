//! The one page over CDP both engines' pages are ([`CdpPage`]).

use std::time::Duration;

use crate::actions::{Area, PageError, Posts, ScreenFrame, Walk};
use async_trait::async_trait;
use bytes::Bytes;
use cdp_pilot::{
    Clip, Commit, CrossSiteFrames, DocumentResponses, Navigation, Page, ScriptId, TargetCommand,
};
use nr_shared::error::chain;
use tokio::sync::watch;
use tokio::time::Instant;

use super::context::ContextGuard;
use super::shot::{self, Camera};
use super::{events, navigate};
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

    /// The page was not closed or its context not disposed.
    fn retired(&mut self) {}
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
        }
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

    /// The page sets off to another document: no document response or navigation of the last one is
    /// kept.
    fn new_navigation(&mut self) {
        if let Some(documents) = self.side().documents() {
            documents.reset();
        }
        self.navigation = None;
    }

    /// Navigate the main frame to `url` within `timeout`, through the context's forwarder when it
    /// goes out through one.
    pub(crate) async fn goto_within(
        &mut self,
        url: &str,
        timeout: Duration,
    ) -> Result<&Navigation, ScrapeError> {
        self.new_navigation();
        let navigation =
            navigate::goto(self.page(), url, timeout, self.context().forwarded()).await?;
        Ok(self.navigation.insert(navigation))
    }

    /// The current navigation's document loaded: what a reply's body is read after.
    pub(crate) async fn loaded(&mut self) -> Result<(), ScrapeError> {
        let Some(navigation) = self.navigation.as_mut() else {
            return Ok(());
        };
        let loaded = navigation.loaded().await;
        loaded.map_err(|e| self.failure("load", e))
    }

    /// Navigate the main frame to `url` by the tool's own navigation, bounded by nothing but its
    /// caller.
    pub(crate) async fn go(&mut self, url: &str) -> Result<Commit, ScrapeError> {
        self.new_navigation();
        let navigation = self
            .page()
            .goto(url)
            .await
            .map_err(|e| self.failure("navigate", e))?;
        Ok(self.navigation.insert(navigation).commit())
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

    /// The page's screenshot (`shot`).
    pub(crate) async fn screenshot(&self) -> Result<Bytes, ScrapeError> {
        shot::screenshot(self).await
    }

    /// Ready the page for another step.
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
        self.navigation = None;
        self.reloaded = false;
        let blank = async {
            let Ok(mut navigation) =
                navigate::goto(self.page(), "about:blank", timeout, None).await
            else {
                return false;
            };
            navigation.loaded().await.is_ok()
        };
        matches!(tokio::time::timeout(timeout, blank).await, Ok(true))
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
    /// Close the page and dispose of its context.
    async fn close(mut self) {
        if let Some(page) = self.page
            && let Err(err) = page.close().await
        {
            tracing::warn!(error = %chain(&err), "a page was not closed");
            if let Some(side) = self.side.as_mut() {
                side.retired();
            }
        }
        drop(self.frames);
        if let Some(context) = self.context
            && let Err(err) = context.dispose().await
        {
            tracing::warn!(error = %chain(&err), "a page's browser context was not disposed");
            if let Some(side) = self.side.as_mut() {
                side.retired();
            }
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

    async fn to(&self, top: f64) -> Result<(), String> {
        Walk::window_to(self, top).await.map_err(|e| e.to_string())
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
    async fn click(&self, selector: &str) -> Result<(), PageError> {
        self.page().click(selector).await.map_err(act_error)
    }

    async fn type_text(&self, text: &str) -> Result<(), PageError> {
        self.page().type_text(text).await.map_err(act_error)
    }

    async fn press(&self, key: &str) -> Result<(), PageError> {
        self.page().press(key).await.map_err(act_error)
    }

    async fn wheel(&self, x: f64, y: f64, dx: f64, dy: f64) -> Result<(), PageError> {
        self.page().wheel(x, y, dx, dy).await.map_err(act_error)
    }

    async fn pointer_move(&self, x: f64, y: f64) -> Result<(), PageError> {
        self.page().mouse_move(x, y).await.map_err(act_error)
    }

    async fn pointer_down(&self, x: f64, y: f64) -> Result<(), PageError> {
        self.page().mouse_down(x, y).await.map_err(act_error)
    }

    async fn pointer_up(&self, x: f64, y: f64) -> Result<(), PageError> {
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
        let mut drawn = self.page().screencast().await.map_err(act_error)?;
        let (frames, receiver) = watch::channel(None);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = frames.closed() => break,
                    changed = drawn.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        let frame = drawn.borrow_and_update().clone();
                        frames.send_replace(frame.map(|f| ScreenFrame {
                            png: f.png,
                            view_width: f.view_width,
                        }));
                    }
                }
            }
        });
        Ok(receiver)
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
        let mut told = posts.told();
        let of = |sent: cdp_pilot::PostsSent| Posts {
            document: sent.document,
            sent: sent.sent,
            open: sent.open,
        };
        let (tell, receiver) = watch::channel(of(*told.borrow_and_update()));
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = tell.closed() => break,
                    changed = told.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        let sent = *told.borrow_and_update();
                        tell.send_replace(of(sent));
                    }
                }
            }
        });
        Ok(receiver)
    }

    /// Bounded by `until`, as a step's navigation is by its deadline, through the context's
    /// forwarder when it goes out through one.
    async fn visit(&mut self, url: &str, until: Instant) -> Result<(), PageError> {
        self.goto_within(url, until.saturating_duration_since(Instant::now()))
            .await
            .map(drop)
            .map_err(|e| match e {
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
