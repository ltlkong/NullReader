//! The browser: one CDP connection to it, how it is reached or started, and what it can do.

mod capabilities;
mod chromium;
mod connection;
mod launch;
mod settings;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, Weak};

use chromey::Handler;
use tokio::sync::watch;

pub use self::capabilities::Capabilities;
pub use self::chromium::{Build, LaunchSettings};
pub use self::connection::{Connection, Connector, Link};
pub use self::launch::{Launch, Process};
pub use self::settings::Settings;
pub(crate) use self::settings::{COMMAND_TIMEOUT, handler_config};
use crate::context::{Context, ContextOptions};
use crate::error::{Error, Result, chain};
use crate::helpers::AbortOnDrop;

/// What `Browser.getVersion` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// `Product/Version`, as `HeadlessChrome/120.0.6099.71`.
    pub product: String,
    /// The version of the DevTools protocol it speaks.
    pub protocol_version: String,
    /// The revision of the browser's source it was built from.
    pub revision: String,
    /// The user agent it sends.
    pub user_agent: String,
    /// Its JavaScript engine's version.
    pub js_version: String,
}

/// What `/json/version` answers, of what is read here.
#[derive(serde::Deserialize)]
struct VersionReply {
    #[serde(rename = "webSocketDebuggerUrl")]
    websocket: String,
}

/// The websocket address of the browser at `url`, an `http(s)://` address: the path its
/// `/json/version` names, on `url`'s host and port.
async fn discover(url: &str) -> Result<String> {
    let version_url = format!("{}/json/version", url.trim_end_matches('/'));
    let unreached = |err: &dyn std::fmt::Display| Error::Transport(format!("{version_url}: {err}"));
    let reply = chromey::browser::request_client()
        .get(&version_url)
        .send()
        .await
        .map_err(|err| unreached(&err))?;
    if !reply.status().is_success() {
        return Err(unreached(&format_args!("HTTP {}", reply.status())));
    }
    let body = reply.bytes().await.map_err(|err| unreached(&err))?;
    let version: VersionReply = serde_json::from_slice(&body)
        .map_err(|err| Error::Other(format!("{version_url} names no websocket address: {err}")))?;
    rebase(&version.websocket, url)
}

/// `advertised`'s path on `reached`'s host and port, `ws` for `http` and `wss` for `https`.
fn rebase(advertised: &str, reached: &str) -> Result<String> {
    let ws: http::Uri = advertised
        .parse()
        .map_err(|err| Error::Other(format!("websocket address {advertised:?}: {err}")))?;
    let base: http::Uri = reached
        .parse()
        .map_err(|err| Error::Other(format!("address {reached:?}: {err}")))?;
    let scheme = match base.scheme_str() {
        Some("http") => "ws",
        Some("https") => "wss",
        _ => return Err(Error::Other(format!("address {reached:?} is not http(s)"))),
    };
    let authority = base
        .authority()
        .ok_or_else(|| Error::Other(format!("address {reached:?} names no host")))?;
    let path = ws
        .path_and_query()
        .map_or("/", http::uri::PathAndQuery::as_str);
    Ok(format!("{scheme}://{authority}{path}"))
}

struct Inner {
    cdp: chromey::Browser,
    settings: Settings,
    /// True while the connection is up; false once its handler ended or it was given up.
    alive: Arc<watch::Sender<bool>>,
    unsupported: Mutex<BTreeSet<String>>,
    _handler: AbortOnDrop<()>,
}

/// A connected browser. Clones share the one connection, which closes when the last goes; contexts
/// and pages hold one, so it lives as long as anything made on it.
#[derive(Clone)]
pub struct Browser(Arc<Inner>);

impl std::fmt::Debug for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browser").finish_non_exhaustive()
    }
}

/// A browser that does not keep the connection open.
pub(crate) struct WeakBrowser(Weak<Inner>);

impl WeakBrowser {
    pub(crate) fn upgrade(&self) -> Option<Browser> {
        self.0.upgrade().map(Browser)
    }
}

impl Browser {
    /// Connect to the browser at `url`: a `ws://` or `wss://` DevTools address, or
    /// `http(s)://host:port`, whose `/json/version` names the browser's websocket path. That path is
    /// taken on `url`'s own host and port: a browser names the address it is bound to, which need
    /// not be the one it is reached at.
    ///
    /// # Errors
    /// [`Error::Transport`] when the browser cannot be reached at `url`; [`Error::Other`] when its
    /// `/json/version` names no websocket address.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use cdp_pilot::{Browser, Settings};
    ///
    /// # async fn example() -> cdp_pilot::Result<()> {
    /// let browser = Browser::connect("http://127.0.0.1:9222", Settings::default()).await?;
    /// let version = browser.version().await?;
    /// assert!(!version.product.is_empty());
    /// # Ok(())
    /// # }
    /// ```
    pub async fn connect(url: impl Into<String>, settings: Settings) -> Result<Browser> {
        let url = url.into();
        let ws = if url.starts_with("http://") || url.starts_with("https://") {
            discover(&url).await?
        } else {
            url
        };
        let (cdp, handler) =
            chromey::Browser::connect_with_config(ws, handler_config(&settings)).await?;
        Ok(Self::start(cdp, handler, settings))
    }

    /// Run the connection's handler until the connection closes, then mark it dead. chromey's
    /// `Handler::run` returns when the socket closes; its `Stream` form would stay quiet and never
    /// report the loss.
    fn start(cdp: chromey::Browser, handler: Handler, settings: Settings) -> Browser {
        let alive = Arc::new(watch::Sender::new(true));
        let ended = alive.clone();
        let task = tokio::spawn(async move {
            if let Err(err) = handler.run().await {
                tracing::debug!(error = %chain(&err), "cdp handler failed");
            }
            ended.send_replace(false);
        });
        Browser(Arc::new(Inner {
            cdp,
            settings,
            alive,
            unsupported: Mutex::default(),
            _handler: AbortOnDrop(task),
        }))
    }

    /// This end of its DevTools connection: the interface of this host that reaches the browser.
    /// `None` over TLS.
    pub fn local_addr(&self) -> Option<std::net::SocketAddr> {
        self.0.cdp.local_addr()
    }

    /// The settings it was connected with.
    pub fn settings(&self) -> &Settings {
        &self.0.settings
    }

    /// The connection is up (as far as is known: a dead socket is noticed when the handler ends, a
    /// stuck one by [`Connection`]'s ping).
    pub fn is_alive(&self) -> bool {
        *self.0.alive.borrow()
    }

    /// Give the connection up; true when it was alive until now.
    pub(crate) fn end(&self) -> bool {
        self.0.alive.send_replace(false)
    }

    /// Told when the connection ends.
    pub(crate) fn watch_alive(&self) -> watch::Receiver<bool> {
        self.0.alive.subscribe()
    }

    pub(crate) fn downgrade(&self) -> WeakBrowser {
        WeakBrowser(Arc::downgrade(&self.0))
    }

    pub(crate) fn cdp(&self) -> &chromey::Browser {
        &self.0.cdp
    }

    /// The commands the browser said it does not implement.
    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            unsupported: self.0.unsupported.lock().expect("unsupported lock").clone(),
        }
    }

    /// `err`, a failure of the command `method`: one the browser does not implement is recorded as
    /// such.
    pub(crate) fn noted(&self, method: &str, err: Error) -> Error {
        match err {
            Error::Unsupported(_) => {
                self.0
                    .unsupported
                    .lock()
                    .expect("unsupported lock")
                    .insert(method.to_string());
                Error::Unsupported(method.to_string())
            }
            err => err,
        }
    }

    /// Run `cmd` on the browser's own session.
    pub(crate) async fn call<C>(&self, cmd: C) -> Result<C::Response>
    where
        C: chromey::Command,
    {
        let method = cmd.identifier();
        match self.cdp().execute(cmd).await {
            Ok(answer) => Ok(answer.result),
            Err(err) => Err(self.noted(&method, err.into())),
        }
    }

    /// What it says of itself (`Browser.getVersion`).
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Browser.getVersion`,
    /// [`Error::Refused`] when it refuses it.
    pub async fn version(&self) -> Result<Version> {
        let v = self
            .cdp()
            .version()
            .await
            .map_err(|e| self.noted("Browser.getVersion", e.into()))?;
        Ok(Version {
            product: v.product,
            protocol_version: v.protocol_version,
            revision: v.revision,
            user_agent: v.user_agent,
            js_version: v.js_version,
        })
    }

    /// Ask the browser to close (`Browser.close`).
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Browser.close`,
    /// [`Error::Refused`] when it refuses it.
    pub async fn close(&self) -> Result<()> {
        self.cdp()
            .close()
            .await
            .map(|_| ())
            .map_err(|e| self.noted("Browser.close", e.into()))
    }

    /// A new browser context: its own cookies, storage, cache and proxy.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Target.createBrowserContext`, [`Error::Refused`] when it refuses it.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use cdp_pilot::{Browser, ContextOptions};
    ///
    /// # async fn example(browser: Browser) -> cdp_pilot::Result<()> {
    /// let context = browser
    ///     .new_context(ContextOptions {
    ///         proxy_server: Some("http://127.0.0.1:8080".to_string()),
    ///         ..ContextOptions::default()
    ///     })
    ///     .await?;
    /// let page = context.new_page().await?;
    /// // ... drive the page ...
    /// page.close().await?;
    /// context.dispose().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn new_context(&self, options: ContextOptions) -> Result<Context> {
        Context::create(self, options).await
    }
}

#[cfg(test)]
#[path = "../../tests/unit/browser/mod.rs"]
mod tests;
