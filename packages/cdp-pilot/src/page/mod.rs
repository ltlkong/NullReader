//! A page (a tab) and everything done to it.

mod agent;
mod body;
mod events;
mod find;
mod frame_session;
mod framed;
mod frames;
mod input;
mod intercept;
mod navigate;
mod posts;
mod screencast;
mod session;
mod shot;
mod storage;
mod traffic;
mod world;

use std::sync::Arc;

use chromey::cdp::browser_protocol::emulation::{
    SetFocusEmulationEnabledParams, SetGeolocationOverrideParams, SetTimezoneOverrideParams,
};
use chromey::cdp::browser_protocol::network::{self, GetCookiesParams, SetCookiesParams};
use chromey::cdp::browser_protocol::page::{
    EventFrameNavigated, RemoveScriptToEvaluateOnNewDocumentParams, ScriptIdentifier,
};
use chromey::cdp::browser_protocol::security::SetIgnoreCertificateErrorsParams;
use futures::StreamExt;
use serde::de::DeserializeOwned;

pub use self::agent::{BrandVersion, UserAgent, UserAgentData};
pub use self::events::{PageEvent, PageEvents, ResourceType};
pub use self::frames::{CrossSiteFrames, TargetCommand};
pub use self::input::ElementBox;
pub use self::intercept::{FailReason, Interception, Pattern, PauseHandler, Paused, ReplyBody};
pub use self::navigate::{Commit, DocumentResponses, Navigation, Response};
pub use self::posts::{Posts, PostsSent};
pub use self::screencast::ScreencastFrame;
use self::session::{PageSession, Session};
pub use self::shot::Clip;
pub use self::storage::{CookieReader, LocalStorage};
pub use self::traffic::{Crossing, Crossings};
use self::world::World;
use crate::browser::Browser;
use crate::context::{Cookie, SetCookie};
use crate::error::{Error, Result};

/// The serialized document: its doctype, written from its fields as the DOM serializes one, and its
/// root element.
const HTML: &str = "(() => { const d = document.doctype; \
                    return (d ? '<!DOCTYPE ' + d.name \
                    + (d.publicId ? ' PUBLIC \"' + d.publicId + '\"' : '') \
                    + (d.systemId ? (d.publicId ? '' : ' SYSTEM') + ' \"' + d.systemId + '\"' : '') \
                    + '>' : '') \
                    + (document.documentElement ? document.documentElement.outerHTML : ''); })()";

/// The most bytes of one reply body the browser keeps for later reading ([`Page::buffer_replies`]).
const REPLY_BUFFER_BYTES: i64 = 10_000_000;

/// The most bytes of the replies' bodies the browser keeps for the page in all.
const REPLIES_BUFFER_BYTES: i64 = 10 * REPLY_BUFFER_BYTES;

/// An init script, to remove it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptId(ScriptIdentifier);

/// A position the page's geolocation API reports, in degrees, and how exact it claims to be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geolocation {
    /// North of the equator (negative: south).
    pub latitude: f64,
    /// East of Greenwich (negative: west).
    pub longitude: f64,
    /// Metres.
    pub accuracy: f64,
}

/// One page.
///
/// # Examples
///
/// ```no_run
/// use std::time::Duration;
///
/// use cdp_pilot::Context;
/// use tokio::time::Instant;
///
/// # async fn example(context: Context) -> cdp_pilot::Result<()> {
/// let page = context.new_page().await?;
/// page.goto("https://example.com/").await?.loaded().await?;
/// let until = Instant::now() + Duration::from_secs(10);
/// page.wait_for("input[name=q]", until).await?;
/// let field = page.find("input[name=q]", until).await?;
/// page.mouse_down(field.x, field.y).await?;
/// page.mouse_up(field.x, field.y).await?;
/// page.type_text("rust").await?;
/// page.press("Enter").await?;
/// let (html, title): (String, String) = page.html_with("document.title").await?;
/// page.close().await?;
/// # Ok(())
/// # }
/// ```
pub struct Page {
    session: PageSession,
    world: World,
}

impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Page").finish_non_exhaustive()
    }
}

impl Page {
    pub(crate) async fn new(page: chromey::Page, browser: Browser) -> Result<Page> {
        let commits = page
            .event_listener::<EventFrameNavigated>()
            .await?
            .filter_map(|e| std::future::ready(e.frame.parent_id.is_none().then_some(())))
            .boxed();
        let world = World::new(browser.settings().world.clone(), commits);
        Ok(Page {
            session: PageSession { page, browser },
            world,
        })
    }

    /// The browser the page is in.
    pub fn browser(&self) -> &Browser {
        &self.session.browser
    }

    /// Run `cmd` on the page's session, its answer left.
    async fn send<C>(&self, cmd: C) -> Result<()>
    where
        C: chromey::Command + Send + 'static,
        C::Response: Send,
    {
        self.session.call(cmd).await.map(|_| ())
    }

    async fn in_world<T: DeserializeOwned>(&self, expression: &str) -> Result<T> {
        self.world.run(&self.session, expression).await
    }

    /// How many documents the page's main frame has committed since the page was opened.
    ///
    /// While the count stays the same, every command answered meanwhile was of one document; a
    /// command sent to a document the page left fails as [`Error::Moved`].
    pub async fn documents(&self) -> u64 {
        self.world.documents().await
    }

    /// The page's events from now on (each call is a stream of its own).
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when it is too busy to
    /// take the page's listeners in time.
    pub async fn events(&self) -> Result<PageEvents> {
        Ok(events::page_events(&self.session.page, self.session.browser.cdp()).await?)
    }

    /// What crosses the network for the page from now on, and for each cross-site frame that
    /// attaches from now on.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when it is too busy to
    /// take the page's listeners in time.
    pub async fn crossings(&self) -> Result<Crossings> {
        traffic::crossings(&self.session.page, &self.session.browser).await
    }

    /// Evaluate `expression` in the isolated world of the main frame's current document.
    ///
    /// # Errors
    /// A script that throws is [`Error::Script`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # async fn example(page: cdp_pilot::Page) -> cdp_pilot::Result<()> {
    /// let links: u32 = page.evaluate("document.links.length").await?;
    /// let fonts: String = page
    ///     .evaluate("document.fonts.ready.then((fonts) => fonts.status)")
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn evaluate<T: DeserializeOwned>(&self, expression: &str) -> Result<T> {
        self.in_world(expression).await
    }

    /// Run `source` in the isolated world of each document the page's main frame loads from now on,
    /// before its own scripts.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Page.addScriptToEvaluateOnNewDocument`, [`Error::Refused`] when it refuses it.
    pub async fn add_init_script(&self, source: &str) -> Result<ScriptId> {
        let params = self.world.init_script(source)?;
        Ok(ScriptId(self.session.call(params).await?.identifier))
    }

    /// Run `source` in the main world of each document the page's main frame loads from now on,
    /// before its own scripts.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Page.addScriptToEvaluateOnNewDocument`, [`Error::Refused`] when it refuses it.
    pub async fn add_page_script(&self, source: &str) -> Result<ScriptId> {
        let params = world::page_script(source)?;
        Ok(ScriptId(self.session.call(params).await?.identifier))
    }

    /// Run the script `id` names on no document to come.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Page.removeScriptToEvaluateOnNewDocument`, [`Error::Refused`] when it refuses it.
    pub async fn remove_init_script(&self, id: ScriptId) -> Result<()> {
        self.send(RemoveScriptToEvaluateOnNewDocumentParams::new(id.0))
            .await
    }

    /// Navigate the main frame to `url`.
    ///
    /// # Errors
    /// A navigation that fails before it commits fails with what the browser said.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use cdp_pilot::{Commit, Page};
    ///
    /// # async fn example(page: Page) -> cdp_pilot::Result<()> {
    /// let mut navigation = page.goto("https://example.com/").await?;
    /// if navigation.commit() == Commit::ErrorPage {
    ///     // The browser's own error page: its load says what went wrong.
    ///     return navigation.loaded().await;
    /// }
    /// navigation.loaded().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn goto(&self, url: &str) -> Result<Navigation> {
        let (page, address) = (self.session.page.clone(), url.to_string());
        navigate::navigate(&self.session.page, async move {
            page.goto(address).await.map(|_| ())
        })
        .await
    }

    /// Reload the main frame's document.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Page.reload`,
    /// [`Error::Refused`] when it refuses it.
    pub async fn reload(&self) -> Result<Commit> {
        navigate::reload(self).await
    }

    /// Follow the main frame's document responses from now on.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when it is too busy to
    /// take the page's listeners in time.
    pub async fn watch_documents(&self) -> Result<DocumentResponses> {
        DocumentResponses::watch(&self.session.page).await
    }

    /// Follow the POSTs the main frame's documents send to their own host from now on.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when it is too busy to
    /// take the page's listeners in time.
    pub async fn follow_posts(&self) -> Result<Posts> {
        Posts::follow(&self.session.page).await
    }

    /// The current document, serialized, and the value of `expression` with it, both read in one
    /// evaluation.
    ///
    /// # Errors
    /// A script that throws is [`Error::Script`].
    pub async fn html_with<T: DeserializeOwned>(&self, expression: &str) -> Result<(String, T)> {
        self.in_world(&format!("[{HTML}, ({expression})]")).await
    }

    /// The main frame's address; none before it has one.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when it does not answer
    /// in time.
    pub async fn url(&self) -> Result<Option<String>> {
        Ok(self.session.page.url().await?)
    }

    /// The page's documents are told they have the focus, whichever window the browser's focus is
    /// on ([`crate::Context::new_window`]).
    pub(crate) async fn emulate_focus(&self) -> Result<()> {
        self.send(SetFocusEmulationEnabledParams::new(true)).await
    }

    /// The page's documents tell `zone` (IANA) as their time zone.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Emulation.setTimezoneOverride`, [`Error::Refused`] when it refuses it.
    pub async fn set_timezone(&self, zone: &str) -> Result<()> {
        self.send(SetTimezoneOverrideParams::new(zone)).await
    }

    /// The page's geolocation API reports `position` (the permission to read it is the context's:
    /// [`crate::Context::grant`]).
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Emulation.setGeolocationOverride`, [`Error::Refused`] when it refuses it.
    pub async fn set_geolocation(&self, position: Geolocation) -> Result<()> {
        self.send(SetGeolocationOverrideParams {
            latitude: Some(position.latitude),
            longitude: Some(position.longitude),
            accuracy: Some(position.accuracy),
            ..Default::default()
        })
        .await
    }

    /// The page's scripts are told `agent` is who its browser is, and the browser sends its
    /// `User-Agent` and `Accept-Language` with the page's requests.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Emulation.setUserAgentOverride`, [`Error::Refused`] when it refuses it.
    pub async fn set_user_agent(&self, agent: &UserAgent) -> Result<()> {
        self.send(agent.cdp()).await
    }

    /// Accept any certificate on this page, and on this page only.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Security.setIgnoreCertificateErrors`, [`Error::Refused`] when it refuses it.
    pub async fn accept_any_certificate(&self) -> Result<()> {
        self.send(SetIgnoreCertificateErrorsParams::new(true)).await
    }

    /// Put `cookies` into the browser through the page's own session (`Network.setCookies`).
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Network.setCookies`,
    /// [`Error::Refused`] when it refuses it.
    pub async fn set_cookies(&self, cookies: &[SetCookie]) -> Result<()> {
        self.send(SetCookiesParams::new(
            cookies.iter().map(SetCookie::cdp).collect(),
        ))
        .await
    }

    /// The cookies the browser sends with a request to any of `urls`, through the page's own
    /// session (`Network.getCookies`).
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Network.getCookies`,
    /// [`Error::Refused`] when it refuses it.
    pub async fn cookies(&self, urls: &[String]) -> Result<Vec<Cookie>> {
        let params = GetCookiesParams {
            urls: Some(urls.to_vec()),
        };
        let answer = self.session.call(params).await?;
        Ok(answer.cookies.iter().map(Cookie::from_cdp).collect())
    }

    /// Keep the bodies of the page's replies for reading once they were received
    /// ([`Paused::reply_body`]).
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Network.enable`,
    /// [`Error::Refused`] when it refuses it.
    pub async fn buffer_replies(&self) -> Result<()> {
        self.send(network::EnableParams {
            max_total_buffer_size: Some(REPLIES_BUFFER_BYTES),
            max_resource_buffer_size: Some(REPLY_BUFFER_BYTES),
            ..Default::default()
        })
        .await
    }

    /// Hand every request the page pauses to `handler`; nothing is paused
    /// until [`Interception::pause`] says what.
    ///
    /// # Errors
    ///
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when it
    /// is too busy to take the page's listeners in time.
    ///
    /// # Examples
    ///
    /// Images failed as a blocker fails them, every other request let go:
    ///
    /// ```no_run
    /// use std::sync::Arc;
    ///
    /// use cdp_pilot::{FailReason, Page, Pattern, PauseHandler, Paused, ResourceType};
    ///
    /// struct NoImages;
    ///
    /// #[async_trait::async_trait]
    /// impl PauseHandler for NoImages {
    ///     async fn paused(&self, request: Paused) {
    ///         let answered = if request.kind() == ResourceType::Image {
    ///             request.fail(FailReason::BlockedByClient).await
    ///         } else {
    ///             request.proceed().await
    ///         };
    ///         if let Err(err) = answered {
    ///             eprintln!("a paused request was not answered: {err}");
    ///         }
    ///     }
    /// }
    ///
    /// # async fn example(page: Page) -> cdp_pilot::Result<()> {
    /// let mut interception = page.intercept(Arc::new(NoImages)).await?;
    /// interception.pause(&[Pattern::of(ResourceType::Image)]).await?;
    /// page.goto("https://example.com/").await?.loaded().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn intercept(&self, handler: Arc<dyn PauseHandler>) -> Result<Interception> {
        Interception::start(self, handler).await
    }

    /// Run `command` in each cross-site iframe of the page as it attaches, before the frame runs,
    /// for as long as the page lives; the returned watch changes it and tells what became of it.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when it is too busy to
    /// take the page's listeners in time.
    pub async fn cross_site_frames(&self, command: TargetCommand) -> Result<CrossSiteFrames> {
        CrossSiteFrames::watch(self, command).await
    }

    /// Close the page.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Page.close`,
    /// [`Error::Refused`] when it refuses it.
    pub async fn close(self) -> Result<()> {
        self.session.page.close().await.map_err(Error::from)
    }
}
