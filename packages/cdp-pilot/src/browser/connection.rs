//! One long-lived connection to a browser, shared by everything a process does in it.
//!
//! It is made lazily, pinged, and replaced when it dies. Each connection has a generation number;
//! whatever lived on a dead generation is the caller's to retire, told through `on_lost`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::{Mutex, watch};

use super::{Browser, WeakBrowser};
use crate::error::Result;

/// How the browser is reached: connected to, or started and then connected to.
#[async_trait]
pub trait Connector: Send + Sync + 'static {
    /// The browser, connected to (and started first, by a connector that starts it).
    async fn connect(&self) -> Result<Browser>;
}

/// The keep-alive ping: `Browser.getVersion` every [`PING_EVERY`], answered within [`PING_TIMEOUT`]
/// or the connection is given up.
const PING_EVERY: Duration = Duration::from_secs(15);
/// A browser that does not answer the ping within this is stuck.
const PING_TIMEOUT: Duration = Duration::from_secs(5);

/// One generation of the connection.
#[derive(Debug, Clone)]
pub struct Link {
    browser: Browser,
    generation: u64,
}

impl Link {
    /// The browser of this generation.
    pub fn browser(&self) -> &Browser {
        &self.browser
    }

    /// Which generation this is, counted from the first.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Its connection is up, as far as is known.
    pub fn is_alive(&self) -> bool {
        self.browser.is_alive()
    }
}

type OnLost = Arc<dyn Fn(u64) + Send + Sync>;

/// The connection to a browser, made again after each loss: each
/// [`Link`] is one generation of it.
///
/// # Examples
///
/// A process's one connection to a browser that runs apart, its pages
/// opened on the live generation:
///
/// ```no_run
/// use cdp_pilot::{Browser, Connection, Connector, ContextOptions, Result, Settings};
///
/// struct Remote;
///
/// #[async_trait::async_trait]
/// impl Connector for Remote {
///     async fn connect(&self) -> Result<Browser> {
///         Browser::connect("http://127.0.0.1:9222", Settings::default()).await
///     }
/// }
///
/// # async fn example() -> Result<()> {
/// let connection = Connection::new(Remote, |generation| {
///     eprintln!("connection {generation} lost: its pages are gone");
/// });
/// let link = connection.get().await?;
/// let context = link.browser().new_context(ContextOptions::default()).await?;
/// let page = context.new_page().await?;
/// # Ok(())
/// # }
/// ```
pub struct Connection {
    connector: Box<dyn Connector>,
    current: Mutex<Option<Link>>,
    generations: AtomicU64,
    on_lost: OnLost,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("current", &self.current)
            .field("generations", &self.generations)
            .finish_non_exhaustive()
    }
}

impl Connection {
    /// `on_lost(generation)` is called (possibly more than once) when that generation is known
    /// dead.
    pub fn new(connector: impl Connector, on_lost: impl Fn(u64) + Send + Sync + 'static) -> Self {
        Self {
            connector: Box::new(connector),
            current: Mutex::new(None),
            generations: AtomicU64::new(0),
            on_lost: Arc::new(on_lost),
        }
    }

    /// The live connection, connecting first if there is none.
    ///
    /// # Errors
    /// What the connector's `connect` returns when the browser cannot be reached or started.
    pub async fn get(&self) -> Result<Link> {
        let mut current = self.current.lock().await;
        if let Some(link) = current.as_ref() {
            if link.is_alive() {
                return Ok(link.clone());
            }
            (self.on_lost)(link.generation());
            *current = None;
        }
        let browser = self.connector.connect().await?;
        let generation = self.generations.fetch_add(1, Ordering::AcqRel) + 1;
        tokio::spawn(lost(
            browser.watch_alive(),
            generation,
            self.on_lost.clone(),
        ));
        tokio::spawn(ping(browser.downgrade(), generation));
        let link = Link {
            browser,
            generation,
        };
        tracing::info!(generation, "cdp connected");
        *current = Some(link.clone());
        Ok(link)
    }

    /// The caller saw `link` fail in a way that means the connection is unusable.
    pub fn invalidate(&self, link: &Link) {
        if link.browser.end() {
            tracing::warn!(generation = link.generation(), "cdp connection invalidated");
        }
    }

    /// Drop the current connection (shutdown).
    pub async fn close(&self) {
        if let Some(link) = self.current.lock().await.take() {
            link.browser.end();
        }
    }
}

/// Tell `on_lost` once the connection of `generation` ends. Not when the browser is merely dropped,
/// as nothing is left on it then.
async fn lost(mut alive: watch::Receiver<bool>, generation: u64, on_lost: OnLost) {
    if alive.wait_for(|alive| !*alive).await.is_ok() {
        tracing::warn!(
            generation,
            "cdp connection closed; reconnecting on next use"
        );
        on_lost(generation);
    }
}

/// `Browser.getVersion` every [`PING_EVERY`]; a missed answer marks the connection dead, so a stuck
/// socket is found here rather than by a caller timing out.
async fn ping(browser: WeakBrowser, generation: u64) {
    loop {
        #[expect(
            clippy::disallowed_methods,
            reason = "the connection's keep-alive ping, no page's readiness"
        )]
        tokio::time::sleep(PING_EVERY).await;
        let Some(browser) = browser.upgrade() else {
            return;
        };
        if !browser.is_alive() {
            return;
        }
        if !matches!(
            tokio::time::timeout(PING_TIMEOUT, browser.cdp().version()).await,
            Ok(Ok(_))
        ) {
            browser.end();
            tracing::warn!(generation, "cdp keep-alive ping failed");
            return;
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/browser/connection.rs"]
mod tests;
