//! The browser the heavy engine drives.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use strum::VariantArray as _;

use crate::interfaces::bundle::{BrowserReport, SessionBundle, SessionState};
use crate::interfaces::tool::{BrowserConfig, NewPage, Source};
use crate::interfaces::{EngineNotes, FetchContext, ScrapeError, Traffic};
use async_trait::async_trait;
use bytes::Bytes;
use cdp_pilot::{Build, Commit, Connection, Connector, Process, Settings, Window};
use nr_shared::machine::Place;
use nr_shared::model::{Format, FormatSpec, Verb};
use nr_shared::time::Clock;
use tokio::time::Instant;

use super::page::{self, HeavyPage};
use crate::engine::cdp::WORLD;
use crate::engine::live::{DocumentResponse, LivePage};
use crate::engine::requests::RequestPolicy;
use crate::net::accept::BrowserAddress;
use crate::net::forward::{Forwarders, WayWatch};

/// Called with the generation of a browser that went away, so pages parked on it can be forgotten.
pub type OnBrowserLost = Arc<dyn Fn(u64) + Send + Sync>;

/// One long-lived browser (a process or a remote connection).
#[async_trait]
pub trait Browser: Send + Sync + 'static {
    /// A page of this browser, as [`Browser::open`] gives it.
    type Page: BrowserPage;

    /// Formats a page of this browser can produce itself, each declared with the properties of its
    /// files.
    fn outputs(&self) -> Vec<FormatSpec>;

    /// The action verbs its pages run ([`crate::actions::Page`]).
    fn acts(&self) -> &'static [Verb];

    /// The interface on which the browser can reach a listener in the scraper, as of its latest
    /// connection.
    fn callback_bind(&self) -> IpAddr {
        Ipv4Addr::LOCALHOST.into()
    }

    /// Make sure the browser is up and return its generation.
    async fn connect(&self) -> Result<u64, ScrapeError>;

    /// A new page in its own context and its own window, using the step's proxy and prepared for
    /// the step with its request policy ([`BrowserPage::prepare`]), holding `place` among the open
    /// pages ([`BrowserPage::hold`]; none for the page that measures the browser, whose place is
    /// kept apart).
    async fn open(
        &self,
        ctx: &FetchContext,
        policy: Arc<dyn RequestPolicy>,
        place: Option<Place>,
    ) -> Result<Self::Page, ScrapeError>;

    /// Close the connection to the browser and, when this scraper launched it, the browser itself.
    async fn close(&self);
}

/// The page as an image, a PNG from its top (the whole page up to [`crate::actions::LOWEST_PX`];
/// `crate::engine::cdp::shot`).
pub const SCREENSHOT: FormatSpec = FormatSpec::new("screenshot", "png", "image/png", false);

/// The browser process this scraper started, if it started one.
type Started = Arc<Mutex<Option<Process>>>;

fn take(process: &Started) -> Option<Process> {
    process.lock().expect("process lock").take()
}

/// How the package drives the browser, on either path: its commands within the package's one
/// bound, as a renderer's.
fn settings() -> Settings {
    Settings {
        ignore_certificate_errors: false,
        world: WORLD.into(),
    }
}

/// The one browser of this process.
#[derive(Debug)]
pub struct HeavyBrowser {
    connection: Connection,
    process: Started,
    /// It was closed ([`Browser::close`]): it is reached or launched no more.
    closed: Arc<AtomicBool>,
    forwarders: Forwarders,
    /// Where the browser connects from, which the forwarders take connections from alone, and the
    /// interface it reaches this process on, which they listen on: both read from the connection
    /// to it, each time it is made.
    browser: BrowserAddress,
    /// The window each of its pages is opened in.
    window: Window,
}

impl HeavyBrowser {
    /// The browser `cfg` reaches, each of its pages opened in a window of its own as `window`
    /// gives ([`cdp_pilot::Context::new_window`]), whichever way the browser is reached.
    pub fn new(cfg: BrowserConfig, build: Build, window: Window, on_lost: OnBrowserLost) -> Self {
        let process = Started::default();
        let closed = Arc::new(AtomicBool::new(false));
        let browser = BrowserAddress::default();
        let connection = Connection::new(
            BrowserConnector {
                cfg,
                build,
                process: process.clone(),
                closed: closed.clone(),
                browser: browser.clone(),
            },
            move |generation| on_lost(generation),
        );
        Self {
            connection,
            process,
            closed,
            forwarders: Forwarders::on(browser.clone()),
            browser,
            window,
        }
    }
}

#[async_trait]
impl Browser for HeavyBrowser {
    type Page = HeavyPage;

    fn outputs(&self) -> Vec<FormatSpec> {
        vec![SCREENSHOT]
    }

    fn acts(&self) -> &'static [Verb] {
        Verb::VARIANTS
    }

    fn callback_bind(&self) -> IpAddr {
        self.browser.local()
    }

    async fn connect(&self) -> Result<u64, ScrapeError> {
        let link = self
            .connection
            .get()
            .await
            .map_err(|e| ScrapeError::engine("browser unavailable", e))?;
        Ok(link.generation())
    }

    async fn open(
        &self,
        ctx: &FetchContext,
        policy: Arc<dyn RequestPolicy>,
        place: Option<Place>,
    ) -> Result<HeavyPage, ScrapeError> {
        let proxy = self.forwarders.browser_proxy(ctx.proxy(), ctx.deadline)?;
        let link = self
            .connection
            .get()
            .await
            .map_err(|e| ScrapeError::engine("browser unavailable", e))?;
        page::open(
            link,
            self.window,
            proxy,
            policy,
            ctx.traffic.clone(),
            &ctx.clock,
            place,
        )
        .await
    }

    /// The connection dropped, then the browser this scraper started closed
    /// ([`cdp_pilot::Process::stop`]). It is reached or launched no more: a
    /// connection under way meanwhile is dropped, and its browser closed, here.
    async fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.connection.close().await;
        if let Some(process) = take(&self.process) {
            process.stop(settings()).await;
        }
    }
}

/// Connects to (or launches) the browser; the connection calls it again after a loss.
struct BrowserConnector {
    cfg: BrowserConfig,
    build: Build,
    process: Started,
    /// The browser was closed: it is connected to no more.
    closed: Arc<AtomicBool>,
    /// Set to the address a found browser was connected at.
    browser: BrowserAddress,
}

#[async_trait]
impl Connector for BrowserConnector {
    async fn connect(&self) -> cdp_pilot::Result<cdp_pilot::Browser> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(cdp_pilot::Error::connector(std::io::Error::other(
                "the browser was closed",
            )));
        }
        let settings = settings();
        match &self.cfg.source {
            Source::Connect(url) => {
                tracing::info!(%url, "connecting to browser");
                cdp_pilot::Browser::connect(url.clone(), settings).await
            }
            Source::Discover(endpoint) => {
                // The debugger requires a numeric Host for HTTP discovery. Resolved here alone, on
                // each connection, so a browser replaced at another address is found there.
                let addresses = tokio::net::lookup_host(endpoint.as_str())
                    .await
                    .map_err(cdp_pilot::Error::connector)?;
                let mut last = cdp_pilot::Error::connector(std::io::Error::other(
                    "the debugger address resolved to no IP",
                ));
                for address in addresses {
                    tracing::info!(%address, "connecting to browser");
                    match cdp_pilot::Browser::connect(format!("http://{address}"), settings.clone())
                        .await
                    {
                        Ok(browser) => {
                            // This end of the connection to the address that answered is where
                            // the browser reaches this process: the network it is on can be
                            // another than the one carrying the API and storage traffic.
                            let local = browser.local_addr().ok_or_else(|| {
                                cdp_pilot::Error::connector(std::io::Error::other(
                                    "the browser's connection is not over plain TCP",
                                ))
                            })?;
                            self.browser.reached(address.ip(), local.ip());
                            return Ok(browser);
                        }
                        Err(err) => last = err,
                    }
                }
                Err(last)
            }
            Source::Launch(executable) => {
                // Called only when the last connection is gone.
                if let Some(old) = take(&self.process) {
                    old.stop(settings.clone()).await;
                }
                let path = executable
                    .path()
                    .await
                    .map_err(cdp_pilot::Error::connector)?;
                tracing::info!(path = %path.display(), "launching browser");
                let process = Process::start(&self.cfg.launch.launch(&self.build, path)).await?;
                let connected =
                    cdp_pilot::Browser::connect(process.devtools_url(), settings).await?;
                *self.process.lock().expect("process lock") = Some(process);
                Ok(connected)
            }
        }
    }
}

/// One page and its context.
#[async_trait]
pub trait BrowserPage: NewPage + LivePage + crate::actions::Page + 'static {
    /// Generation of the browser this page lives in.
    fn generation(&self) -> u64;

    /// Hold `place` among the browser's open pages until the page's context is gone (its
    /// disposal gives it back, however the page ends) or the page is parked
    /// ([`BrowserPage::vacate`]).
    fn hold(&mut self, place: Place);

    /// Give back the place the page holds among the open pages: it is parked, its context kept.
    fn vacate(&mut self);

    /// Set a kept page up for another step.
    async fn prepare(
        &mut self,
        policy: Arc<dyn RequestPolicy>,
        traffic: Traffic,
        deadline: Instant,
    ) -> Result<(), ScrapeError>;

    /// Put the bundle's cookies into the page's context, on top of whatever it already has: those
    /// not expired by `clock`.
    async fn apply_session(
        &mut self,
        session: &SessionBundle,
        clock: Clock,
    ) -> Result<(), ScrapeError>;

    /// Navigate the main frame to `url`, by `until`: what it committed, the document asked or the
    /// browser's own error page in its place, which the page is driven on with as any document it
    /// goes to (`crate::engine::drive`).
    async fn goto(&mut self, url: &str, until: Instant) -> Result<Commit, ScrapeError>;

    /// The step of `notes` watches its way to `url`'s site through the page's exit until the watch
    /// is dropped: it stands at its exit while its proxy opens a tunnel there. None where the page
    /// goes out through no forwarder.
    fn watch_way(&self, url: &str, notes: &EngineNotes) -> Option<WayWatch>;

    /// The main document's response for the current navigation; none when the browser recorded
    /// none.
    async fn response(&self) -> Result<Option<DocumentResponse>, ScrapeError>;

    /// The body of the current document's reply as it was sent, once its load came.
    async fn sent_body(&mut self) -> Result<Bytes, ScrapeError> {
        Err(ScrapeError::engine(
            "reply body",
            "this browser hands over no reply's body",
        ))
    }

    /// One of the browser's own outputs ([`Browser::outputs`]) of the page as it is now, made by
    /// `until` (the step's time to watch its page) or the step fails: an output is one with its
    /// scrape.
    async fn output(&mut self, format: &Format, until: Instant) -> Result<Bytes, ScrapeError>;

    /// Cookies and storage, for a session bundle; cookies or storage it could not read at all are
    /// an error.
    async fn session_state(&mut self) -> Result<SessionState, ScrapeError>;

    /// Who this page's browser says it is.
    async fn report(&mut self) -> Result<BrowserReport, ScrapeError> {
        Err(ScrapeError::engine(
            "browser report",
            "this browser does not report who it is",
        ))
    }

    /// Accept any certificate on this page, and on this page only.
    async fn accept_any_certificate(&mut self) -> Result<(), ScrapeError>;

    /// Idle the page so it can be kept for the site's next step.
    async fn idle(&mut self) -> bool;

    /// Close and wait for it.
    async fn close(self);
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/heavy/browser.rs"]
mod tests;
