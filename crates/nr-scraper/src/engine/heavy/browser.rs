//! The browser the heavy engine drives.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::interfaces::bundle::{BrowserReport, SessionBundle, SessionState};
use crate::interfaces::tool::{BrowserConfig, NewPage, Source};
use crate::interfaces::{FetchContext, ScrapeError, Traffic};
use async_trait::async_trait;
use bytes::Bytes;
use cdp_pilot::{Build, Connection, Connector, Process, Settings};
use nr_shared::model::{Format, FormatSpec, Verb};
use tokio::time::Instant;

use super::page::{self, HeavyPage};
use crate::engine::cdp::WORLD;
use crate::engine::live::{DocumentResponse, LivePage};
use crate::engine::requests::RequestPolicy;
use crate::net::forward::Forwarders;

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

    /// The interface on which the browser can reach a listener in the scraper.
    fn callback_bind(&self) -> IpAddr {
        Ipv4Addr::LOCALHOST.into()
    }

    /// Make sure the browser is up and return its generation.
    async fn connect(&self) -> Result<u64, ScrapeError>;

    /// A new page in its own context, using the step's proxy and prepared for the step with its
    /// request policy ([`BrowserPage::prepare`]).
    async fn open(
        &self,
        ctx: &FetchContext,
        policy: Arc<dyn RequestPolicy>,
    ) -> Result<Self::Page, ScrapeError>;

    /// Close the connection to the browser and, when this scraper launched it, the browser itself.
    async fn close(&self);
}

/// The page as an image, a PNG from its top (the whole page up to [`crate::actions::LOWEST_PX`];
/// `crate::engine::cdp::shot`).
pub const SCREENSHOT: FormatSpec = FormatSpec::new("screenshot", "png", "image/png", false);

/// How long a command to the browser may take.
pub(crate) const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

/// The browser process this scraper started, if it started one.
type Started = Arc<Mutex<Option<Process>>>;

fn take(process: &Started) -> Option<Process> {
    process.lock().expect("process lock").take()
}

/// How the package drives the browser, on either path.
fn settings() -> Settings {
    Settings {
        command_timeout: COMMAND_TIMEOUT,
        ignore_certificate_errors: false,
        world: WORLD.into(),
    }
}

/// The one browser of this process.
#[derive(Debug)]
pub struct HeavyBrowser {
    connection: Connection,
    process: Started,
    forwarders: Forwarders,
    callback_bind: IpAddr,
}

impl HeavyBrowser {
    /// The browser `cfg` reaches.
    pub fn new(cfg: BrowserConfig, build: Build, on_lost: OnBrowserLost) -> Self {
        let process = Started::default();
        let connection = Connection::new(
            BrowserConnector {
                cfg,
                build,
                process: process.clone(),
            },
            move |generation| on_lost(generation),
        );
        Self {
            connection,
            process,
            forwarders: Forwarders::default(),
            callback_bind: Ipv4Addr::LOCALHOST.into(),
        }
    }

    /// Use the browser-facing interface for callbacks and HTTP proxy forwarders.
    #[must_use]
    pub fn with_callback_bind(mut self, bind: IpAddr) -> Self {
        self.callback_bind = bind;
        self.forwarders = Forwarders::on(bind);
        self
    }
}

#[async_trait]
impl Browser for HeavyBrowser {
    type Page = HeavyPage;

    fn outputs(&self) -> Vec<FormatSpec> {
        vec![SCREENSHOT]
    }

    fn acts(&self) -> &'static [Verb] {
        &Verb::ALL
    }

    fn callback_bind(&self) -> IpAddr {
        self.callback_bind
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
    ) -> Result<HeavyPage, ScrapeError> {
        let proxy = self.forwarders.browser_proxy(ctx.proxy(), ctx.deadline)?;
        let link = self
            .connection
            .get()
            .await
            .map_err(|e| ScrapeError::engine("browser unavailable", e))?;
        page::open(link, proxy, policy, ctx.traffic.clone()).await
    }

    /// The connection dropped, then the browser this scraper started closed
    /// ([`cdp_pilot::Process::stop`]).
    async fn close(&self) {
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
}

#[async_trait]
impl Connector for BrowserConnector {
    async fn connect(&self) -> cdp_pilot::Result<cdp_pilot::Browser> {
        let settings = settings();
        match &self.cfg.source {
            Source::Connect(url) => {
                tracing::info!(%url, "connecting to browser");
                cdp_pilot::Browser::connect(url.clone(), settings).await
            }
            Source::Discover(endpoint) => {
                // The debugger requires a numeric Host for HTTP discovery.
                // Resolve again on reconnect so renderer replacements can change IP.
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
                        Ok(browser) => return Ok(browser),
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

    /// Set a kept page up for another step.
    async fn prepare(
        &mut self,
        policy: Arc<dyn RequestPolicy>,
        traffic: Traffic,
        deadline: Instant,
    ) -> Result<(), ScrapeError>;

    /// Put the bundle's cookies into the page's context, on top of whatever it already has.
    async fn apply_session(&mut self, session: &SessionBundle) -> Result<(), ScrapeError>;

    /// Navigate the main frame to `url`, within `timeout`.
    async fn goto(&mut self, url: &str, timeout: Duration) -> Result<(), ScrapeError>;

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

    /// One of the browser's own outputs ([`Browser::outputs`]) of the page as it is now.
    async fn output(&mut self, format: &Format) -> Result<Bytes, ScrapeError>;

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
