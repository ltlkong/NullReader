//! The light engine's renderer ([`Renderer`], pages [`RenderPage`]) and its CDP implementation on
//! `cdp-pilot` ([`LightRenderer`]).

use std::error::Error;
use std::fmt::Display;
use std::sync::{Arc, Mutex};

use crate::engine::live::LivePage;
use crate::interfaces::ScrapeError;
use crate::interfaces::bundle::{BrowserIdentity, Cookie};
use crate::interfaces::tool::RenderTool;
use async_trait::async_trait;
use cdp_pilot::{Browser, Connection, Connector, Link, Settings};
use nr_shared::error::chain;
use nr_shared::machine::{Capacity, Place, Sampler};
use nr_shared::model::{Failure, FailureReason, Verb};
use tokio::time::Instant;

use super::page::{self, LightPage};
use crate::engine::cdp::WORLD;
use crate::engine::drive::Driven;

/// What a page is opened with ([`Renderer::open`]).
#[derive(Debug)]
pub struct RenderRequest<'a> {
    /// The HTTP proxy every request of the page goes to (`http://host:port`).
    pub proxy: &'a str,
    /// Cookies to put into the page's context before it loads.
    pub cookies: &'a [Cookie],
    /// The origin of the step's site, whose session the cookies are.
    pub origin: &'a str,
    /// Who the step presents itself as.
    pub identity: &'a BrowserIdentity,
    /// The step's deadline: a page not open by then fails as out of time.
    pub deadline: Instant,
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

    /// Release long-lived resources (connections) at shutdown.
    async fn close(&self) {}
}

/// One renderer page, read as every live page is ([`LivePage`]).
#[async_trait]
pub trait RenderPage: LivePage + crate::actions::Page {
    /// Navigate the main frame to `url`; return once it committed the document (it goes on
    /// loading).
    async fn goto(&mut self, url: &str) -> Result<(), ScrapeError>;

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
}

impl std::fmt::Debug for LightRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LightRenderer")
            .field("connections", &self.connections)
            .field("tabs", &self.tabs)
            .finish_non_exhaustive()
    }
}

/// One of the pages open at once, and the connection it renders on.
pub(crate) struct Tab {
    /// Its own connection, none on the one connection of a tool that holds many contexts.
    connection: Option<usize>,
    connections: Arc<Mutex<Connections>>,
    place: Option<Place>,
    retired: bool,
}

impl Tab {
    /// Its page's context was not disposed: the tab is not given back.
    pub(crate) fn retire(&mut self) {
        self.retired = true;
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        let mut connections = self.connections.lock().expect("connections lock");
        if self.retired {
            connections.retired.extend(self.place.take());
            tracing::warn!(
                connection = ?self.connection,
                "a renderer tab whose context was not disposed is retired"
            );
            return;
        }
        connections.free.extend(self.connection);
    }
}

struct RenderConnector {
    tool: Arc<dyn RenderTool>,
}

#[async_trait]
impl Connector for RenderConnector {
    async fn connect(&self) -> cdp_pilot::Result<Browser> {
        let ws = self
            .tool
            .endpoint()
            .await
            .map_err(cdp_pilot::Error::connector)?;
        Browser::connect(ws, settings()).await
    }
}

impl LightRenderer {
    /// The renderer `tool` is, its pages open at once a capacity of `sampler` (the process's),
    /// never more than its tool takes.
    pub fn new(tool: impl RenderTool, sampler: &Sampler) -> Self {
        let tool: Arc<dyn RenderTool> = Arc::new(tool);
        let tabs = match tool.most_tabs() {
            Some(most) => sampler.capacity_within(most),
            None => sampler.capacity(),
        };
        Self {
            connections: Arc::default(),
            tabs,
            tool,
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

    async fn open_page(&self, req: &RenderRequest<'_>) -> Result<LightPage, ScrapeError> {
        let place = self.tabs.place().await;
        let (index, connection) = self.connection_for_tab();
        let tab = Tab {
            connection: index,
            connections: self.connections.clone(),
            place: Some(place),
            retired: false,
        };
        let link = connection
            .get()
            .await
            .map_err(|e| unavailable(&*self.tool, "connect", &e))?;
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

    async fn open(&self, req: RenderRequest<'_>) -> Result<Box<dyn RenderPage>, ScrapeError> {
        match tokio::time::timeout_at(req.deadline, self.open_page(&req)).await {
            Ok(page) => Ok(Box::new(page?)),
            Err(_) => Err(timed_out(
                &*self.tool,
                "open page",
                "no page before the step's deadline",
            )),
        }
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
