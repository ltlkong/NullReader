//! The light engine's renderer ([`Renderer`], pages [`RenderPage`]) and its CDP implementation on
//! `cdp-pilot` ([`LightRenderer`]).

use std::error::Error;
use std::fmt::Display;
use std::sync::{Arc, Mutex};

use crate::engine::live::LivePage;
use crate::interfaces::bundle::{BrowserIdentity, Cookie};
use crate::interfaces::tool::RenderTool;
use crate::interfaces::{EngineNotes, ScrapeError};
use async_trait::async_trait;
use cdp_pilot::{Browser, Connection, Connector, ContextId, Link, Settings};
use nr_shared::error::chain;
use nr_shared::machine::{Capacity, Place, Sampler};
use nr_shared::model::{Failure, FailureReason, Verb};
use nr_shared::time::Clock;
use tokio::time::Instant;
use url::{Host, Url};

use super::page::{self, LightPage};
use crate::engine::cdp::{Room, WORLD};
use crate::engine::drive::Driven;
use crate::net::accept::BrowserAddress;

/// What a page is opened with ([`Renderer::open`]).
#[derive(Debug)]
pub struct RenderRequest<'a> {
    /// The HTTP proxy every request of the page goes to (`http://host:port`).
    pub proxy: &'a str,
    /// Cookies to put into the page's context before it loads.
    pub cookies: &'a [Cookie],
    /// The origin of the step's site, whose session the cookies are.
    pub origin: &'a str,
    /// The clock the step reads the time by: a cookie expired by it is not planted.
    pub clock: Clock,
    /// Who the step presents itself as.
    pub identity: &'a BrowserIdentity,
    /// Where the step notes that it waits for a tab ([`EngineNotes::room`]): a step whose deadline
    /// comes meanwhile waited on its own scraper.
    pub notes: EngineNotes,
}

/// Runs pages' JavaScript.
#[async_trait]
pub trait Renderer: Send + Sync + 'static {
    /// A page in a context of its own, behind the request's proxy, with its cookies, closed with
    /// its context by [`RenderPage::close`].
    async fn open(&self, req: RenderRequest<'_>) -> Result<Box<dyn RenderPage>, ScrapeError>;

    /// The action verbs its pages run ([`crate::actions::Page`]).
    fn acts(&self) -> &'static [Verb];

    /// It lays its pages out: where each element is and how big, so what is in view.
    fn lays_out(&self) -> bool;

    /// It gives the elements of a shadow tree that tree's style rules alone, as a browser does.
    /// Where it gives them the document's rules too, the probe reads what it hides as a browser
    /// draws it (`probe.js`, `drawn`).
    fn scopes_styles(&self) -> bool;

    /// The address its pages' requests come from: the one its connection was last made to, kept
    /// current. The relay takes their connections from it alone.
    fn address(&self) -> BrowserAddress;

    /// Its tool is there to render: the connection to it up, or made once now
    /// ([`crate::engine::ScrapeEngine::reach`]).
    ///
    /// # Errors
    /// `unavailable` when its tool cannot be connected to.
    async fn reach(&self) -> Result<(), ScrapeError>;

    /// Release long-lived resources (connections) at shutdown.
    async fn close(&self) {}
}

/// One renderer page, read as every live page is ([`LivePage`]).
#[async_trait]
pub trait RenderPage: LivePage + crate::actions::Page {
    /// Navigate the main frame to `url` by `until`; return once it committed the document (it goes
    /// on loading).
    async fn goto(&mut self, url: &str, until: Instant) -> Result<(), ScrapeError>;

    /// Run `source` in the main world of each document the page's main frame loads from now on,
    /// before its own scripts.
    async fn add_page_script(&mut self, source: &str) -> Result<(), ScrapeError>;

    /// Close the page, then dispose of its context; return once both are done.
    async fn close(self: Box<Self>);
}

/// A renderer's page is driven as every live page is ([`crate::engine::drive`]).
impl Driven for dyn RenderPage {
    fn acted(&mut self) -> &mut dyn crate::actions::Page {
        self
    }

    fn seen(&self) -> &dyn crate::actions::Page {
        self
    }
}

/// How the connection drives the renderer.
fn settings() -> Settings {
    Settings {
        world: WORLD.into(),
        ..Settings::default()
    }
}

/// The tool is not there to render: its connection is down or gone.
fn unavailable(tool: &dyn RenderTool, what: &str, err: &(dyn Error + 'static)) -> ScrapeError {
    Failure::new(
        FailureReason::Unavailable,
        format!("{} {what}: {}", tool.name(), chain(err)),
    )
    .into()
}

/// The tool did not answer in time.
fn timed_out(tool: &dyn RenderTool, what: &str, err: impl Display) -> ScrapeError {
    Failure::new(
        FailureReason::Timeout,
        format!("{} {what}: {err}", tool.name()),
    )
    .into()
}

/// What a renderer's page's failures are to a step.
pub(crate) struct RenderFailures {
    connection: Arc<Connection>,
    link: Link,
    tool: Arc<dyn RenderTool>,
}

impl RenderFailures {
    /// The connection gone is the tool not being there.
    pub(crate) fn failure(&self, what: &str, err: cdp_pilot::Error) -> ScrapeError {
        if err.is_transport() {
            self.connection.invalidate(&self.link);
            return unavailable(&*self.tool, what, &err);
        }
        match err {
            cdp_pilot::Error::Timeout => timed_out(&*self.tool, what, err),
            cdp_pilot::Error::PageGone => unavailable(&*self.tool, what, &err),
            err => self.tool.refused(what, &err),
        }
    }

    /// Something the tool cannot do for the step, doing `what`.
    pub(crate) fn refused(&self, what: &str, err: impl Display) -> ScrapeError {
        self.tool.refused(what, &err)
    }
}

/// The light engine's renderer: a tool reached over CDP.
pub struct LightRenderer {
    tool: Arc<dyn RenderTool>,
    /// The address its connections were last made to.
    address: BrowserAddress,
    connections: Arc<Mutex<Connections>>,
    tabs: Capacity,
}

/// The renderer's connections: one, or one per tab for a tool whose connection holds one context.
#[derive(Debug, Default)]
struct Connections {
    made: Vec<Arc<Connection>>,
    /// The connections no tab uses (indices into `made`), for a tool whose connection holds one
    /// context.
    free: Vec<usize>,
    /// The places of the tabs retired: never given back.
    retired: Vec<Place>,
    /// The tabs whose contexts the tool keeps past the connection lost under them, each given back
    /// once its context is disposed through the next ([`LightRenderer::dispose_left`]).
    left: Vec<(ContextId, Place)>,
}

impl std::fmt::Debug for LightRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LightRenderer")
            .field("connections", &self.connections)
            .field("tabs", &self.tabs)
            .finish_non_exhaustive()
    }
}

/// One of the pages open at once, and the connection it renders on: what its page's context takes
/// of the renderer ([`Room`]), given back (dropped) once that context is gone.
pub(crate) struct Tab {
    /// Its own connection, none on the one connection of a tool that holds many contexts.
    connection: Option<usize>,
    connections: Arc<Mutex<Connections>>,
    place: Option<Place>,
    /// Where its page's context stands once its make or its disposal ended.
    context: TabContext,
}

/// Where a tab's context stands once its make or its disposal ended: the tab is given back only
/// once its context is gone.
#[derive(Debug)]
enum TabContext {
    /// Disposed, not made, or gone with the connection it was the one context of.
    Gone,
    /// The tool keeps it past the connection lost under it: disposed through the next.
    Left(ContextId),
    /// Not known gone, and never to be disposed: the tab is never given back.
    Kept,
}

impl Tab {
    /// Give up the tab's own connection, made through `link`, so that the one context it may hold
    /// goes with it: true; false on the one connection of a tool that holds many contexts.
    fn give_up_connection(&self, link: &Link) -> bool {
        let Some(index) = self.connection else {
            return false;
        };
        let connection = self.connections.lock().expect("connections lock").made[index].clone();
        connection.invalidate(link);
        true
    }
}

impl Room for Tab {
    /// A make that failed on the tab's own connection gives that connection up, and the context it
    /// may have left goes with it: a tool that holds one context per connection can keep the context
    /// of a make it failed, and then refuses every make on that connection (2026-12-08: a make failed
    /// with `InflightConnection`, then 21 refused in 40 ms, `Cannot have more than one browser
    /// context at a time`). On the one connection of a tool that holds many contexts, a make the tool
    /// answered made none; one it did not answer may have made a context whose id is not known,
    /// which is never disposed, so the tab is retired.
    fn unmade(&mut self, link: &Link, err: &cdp_pilot::Error) {
        let unanswered = err.is_transport()
            || matches!(err, cdp_pilot::Error::Timeout | cdp_pilot::Error::Other(_));
        if !self.give_up_connection(link) && unanswered {
            self.context = TabContext::Kept;
        }
    }

    /// A context the tool refused to dispose retires the tab. One whose disposal lost its
    /// connection goes with it where it was that connection's one context, the connection given
    /// up; else the tool keeps it, to be disposed through the next connection.
    fn undisposed(&mut self, link: &Link, context: ContextId, err: &cdp_pilot::Error) {
        self.context = if !err.is_transport() {
            TabContext::Kept
        } else if self.give_up_connection(link) {
            TabContext::Gone
        } else {
            TabContext::Left(context)
        };
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        let mut connections = self.connections.lock().expect("connections lock");
        match std::mem::replace(&mut self.context, TabContext::Gone) {
            TabContext::Gone => connections.free.extend(self.connection),
            TabContext::Left(context) => {
                tracing::info!(
                    "a renderer tab is given back once its context, left on the tool by the \
                     connection lost under it, is disposed through the next"
                );
                connections
                    .left
                    .extend(self.place.take().map(|place| (context, place)));
            }
            TabContext::Kept => {
                tracing::warn!(
                    connection = ?self.connection,
                    "a renderer tab whose context is not known gone is retired"
                );
                connections.retired.extend(self.place.take());
            }
        }
    }
}

struct RenderConnector {
    tool: Arc<dyn RenderTool>,
    /// Set to the address the connection was made to.
    address: BrowserAddress,
}

#[async_trait]
impl Connector for RenderConnector {
    /// The DevTools address's host is resolved here and connected to by its IP, so the address the
    /// connection was made to is known, as the heavy engine's browser found by its debugger address.
    async fn connect(&self) -> cdp_pilot::Result<Browser> {
        let ws = self
            .tool
            .endpoint()
            .await
            .map_err(cdp_pilot::Error::connector)?;
        let mut url = Url::parse(&ws).map_err(cdp_pilot::Error::connector)?;
        let host = match url.host() {
            Some(Host::Domain(domain)) => domain.to_string(),
            Some(Host::Ipv4(ip)) => ip.to_string(),
            Some(Host::Ipv6(ip)) => ip.to_string(),
            None => {
                return Err(cdp_pilot::Error::connector(std::io::Error::other(
                    "the renderer's DevTools address names no host",
                )));
            }
        };
        let Some(port) = url.port_or_known_default() else {
            return Err(cdp_pilot::Error::connector(std::io::Error::other(
                "the renderer's DevTools address names no port",
            )));
        };
        let addresses = tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(cdp_pilot::Error::connector)?;
        let mut last = cdp_pilot::Error::connector(std::io::Error::other(
            "the renderer's DevTools address resolved to no IP",
        ));
        for address in addresses {
            url.set_ip_host(address.ip()).map_err(|()| {
                cdp_pilot::Error::connector(std::io::Error::other(
                    "the renderer's DevTools address takes no IP host",
                ))
            })?;
            match Browser::connect(url.to_string(), settings()).await {
                Ok(browser) => {
                    self.address.set(address.ip());
                    return Ok(browser);
                }
                Err(err) => last = err,
            }
        }
        Err(last)
    }
}

impl LightRenderer {
    /// The renderer `tool` is, its pages open at once a capacity of `sampler` (the process's),
    /// never more than its tool takes.
    pub fn new(tool: impl RenderTool, sampler: &Sampler) -> Self {
        let tool: Arc<dyn RenderTool> = Arc::new(tool);
        tracing::info!(tool = tool.name(), "rendering enabled");
        let tabs = match tool.most_tabs() {
            Some(most) => sampler.capacity_within(most),
            None => sampler.capacity(),
        };
        Self {
            connections: Arc::default(),
            tabs,
            tool,
            address: BrowserAddress::default(),
        }
    }

    /// The first connection to the tool, the only one of a tool whose connection holds many
    /// contexts.
    pub fn connection(&self) -> Arc<Connection> {
        let mut connections = self.connections.lock().expect("connections lock");
        if connections.made.is_empty() {
            let first = self.made(&mut connections);
            if !self.tool.many_contexts() {
                connections.free.push(first);
            }
        }
        connections.made[0].clone()
    }

    /// A new connection to the tool, and its index.
    fn made(&self, connections: &mut Connections) -> usize {
        connections.made.push(Arc::new(Connection::new(
            RenderConnector {
                tool: self.tool.clone(),
                address: self.address.clone(),
            },
            |_| {},
        )));
        connections.made.len() - 1
    }

    /// The connection a new tab renders on.
    fn connection_for_tab(&self) -> (Option<usize>, Arc<Connection>) {
        let mut connections = self.connections.lock().expect("connections lock");
        if self.tool.many_contexts() {
            if connections.made.is_empty() {
                self.made(&mut connections);
            }
            return (None, connections.made[0].clone());
        }
        let index = match connections.free.pop() {
            Some(index) => index,
            None => self.made(&mut connections),
        };
        (Some(index), connections.made[index].clone())
    }

    /// Dispose, through the tool's connection as it is now, the contexts left on it by the
    /// connection lost under them, and give their tabs back; in a task of its own, which no step's
    /// end cuts short. A context not disposed for its connection lost again waits for the next; one
    /// the tool refused to dispose retires its tab.
    fn dispose_left(&self) {
        let left = std::mem::take(&mut self.connections.lock().expect("connections lock").left);
        if left.is_empty() {
            return;
        }
        let connection = self.connection();
        let connections = self.connections.clone();
        tokio::spawn(async move {
            let link = match connection.get().await {
                Ok(link) => link,
                Err(err) => {
                    tracing::warn!(error = %chain(&err), "the renderer's contexts left by a lost connection wait for the next");
                    connections
                        .lock()
                        .expect("connections lock")
                        .left
                        .extend(left);
                    return;
                }
            };
            for (context, place) in left {
                match link.browser().dispose_context(&context).await {
                    Ok(()) => {
                        tracing::info!(
                            "a renderer tab is given back: its context left by a lost connection is disposed"
                        );
                        drop(place);
                    }
                    Err(err) if err.is_transport() => {
                        connections
                            .lock()
                            .expect("connections lock")
                            .left
                            .push((context, place));
                    }
                    Err(err) => {
                        tracing::warn!(error = %chain(&err), "a renderer tab whose context the tool did not dispose is retired");
                        connections
                            .lock()
                            .expect("connections lock")
                            .retired
                            .push(place);
                    }
                }
            }
        });
    }

    async fn open_page(&self, req: &RenderRequest<'_>) -> Result<LightPage, ScrapeError> {
        // The tabs the contexts left on the tool hold come back before a place is waited for.
        self.dispose_left();
        // A step waiting for a tab, or for the renderer to be reached, waits on its own scraper.
        let (tab, connection, link) = req
            .notes
            .room(async {
                let place = self.tabs.place().await;
                let (index, connection) = self.connection_for_tab();
                let tab = Tab {
                    connection: index,
                    connections: self.connections.clone(),
                    place: Some(place),
                    context: TabContext::Gone,
                };
                let link = connection.get().await;
                (tab, connection, link)
            })
            .await;
        let link = link.map_err(|e| unavailable(&*self.tool, "connect", &e))?;
        let failures = RenderFailures {
            connection: connection.clone(),
            link: link.clone(),
            tool: self.tool.clone(),
        };
        page::open(link, req, failures, tab).await
    }
}

#[async_trait]
impl Renderer for LightRenderer {
    fn acts(&self) -> &'static [Verb] {
        self.tool.acts()
    }

    fn lays_out(&self) -> bool {
        self.tool.lays_out()
    }

    fn scopes_styles(&self) -> bool {
        self.tool.scopes_styles()
    }

    fn address(&self) -> BrowserAddress {
        self.address.clone()
    }

    /// Through its first connection ([`LightRenderer::connection`]), as the contexts a lost
    /// connection left are disposed: the one connection of a tool whose connection holds many
    /// contexts; of a tool with a connection per tab, the first, which a tab takes or holds.
    async fn reach(&self) -> Result<(), ScrapeError> {
        self.connection()
            .get()
            .await
            .map(drop)
            .map_err(|e| unavailable(&*self.tool, "connect", &e))
    }

    /// Unbounded but by the step: its deadline is the runner's ([`EngineNotes::room`]).
    async fn open(&self, req: RenderRequest<'_>) -> Result<Box<dyn RenderPage>, ScrapeError> {
        Ok(Box::new(self.open_page(&req).await?))
    }

    async fn close(&self) {
        let made = self
            .connections
            .lock()
            .expect("connections lock")
            .made
            .clone();
        for connection in made {
            connection.close().await;
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/light/render.rs"]
mod tests;
