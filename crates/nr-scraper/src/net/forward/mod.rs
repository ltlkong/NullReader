//! Local proxy forwarders, so a browser gets its step's HTTP proxy without credentials to answer.
//!
//! A forwarder listens where the browser reaches it (loopback for a browser this process started,
//! the interface that reaches a browser found by its debugger address) and takes a connection from
//! the browser's own address alone ([`BrowserAddress`]): any other is closed with nothing sent, so
//! no one else on that network goes out through the upstream with its credentials.

mod record;
mod serve;
#[cfg(test)]
#[path = "../../../tests/unit/net/forward/mod.rs"]
mod tests;
mod ways;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use http::HeaderValue;
use nr_shared::model::{Failure, FailureReason, ProxyRef};
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};
use url::Url;

use self::record::Failures;
pub(crate) use self::ways::WayWatch;
use self::ways::Ways;
use crate::interfaces::helpers::{AbortOnDrop, Exit};
use crate::interfaces::{EngineNotes, ScrapeError};
use crate::net::accept::BrowserAddress;

/// The proxy a browser context is given for a step.
#[derive(Debug)]
pub(crate) struct BrowserProxy {
    /// `scheme://host:port`, with no credentials.
    pub server: String,
    /// The forwarder `server` is, for an HTTP upstream; held for as long as the context uses it.
    pub forwarded: Option<Forwarded>,
}

/// The upstream a forwarder passes requests on to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Upstream {
    host: String,
    port: u16,
    /// `Basic ...`, when the proxy takes credentials.
    authorization: Option<HeaderValue>,
}

impl Upstream {
    fn of(endpoint: &Exit) -> Result<Self, String> {
        let authorization = match &endpoint.username {
            Some(user) => {
                let pair = format!("{user}:{}", endpoint.password.as_deref().unwrap_or(""));
                let mut value =
                    HeaderValue::try_from(format!("Basic {}", BASE64_STANDARD.encode(pair)))
                        .map_err(|e| e.to_string())?;
                value.set_sensitive(true);
                Some(value)
            }
            None => None,
        };
        Ok(Self {
            // `Url` writes an IPv6 host in brackets; a socket takes it bare.
            host: endpoint
                .host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_string(),
            port: endpoint.port,
            authorization,
        })
    }
}

struct Held {
    forwarder: Arc<Forwarder>,
    holders: usize,
}

type Running = Mutex<HashMap<Upstream, Held>>;

/// The forwarders of one scraper process, one per upstream.
#[derive(Clone)]
pub(crate) struct Forwarders {
    running: Arc<Running>,
    browser: BrowserAddress,
}

impl std::fmt::Debug for Forwarders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Forwarders").finish_non_exhaustive()
    }
}

impl Forwarders {
    /// Forwarders for `browser`: each listening on the interface it reaches this process on as it
    /// starts ([`BrowserAddress::local`]), taking connections from it alone.
    pub(crate) fn on(browser: BrowserAddress) -> Self {
        Self {
            running: Arc::default(),
            browser,
        }
    }

    /// The proxy a browser context is given for the step's seed: `None` to connect directly.
    pub(crate) fn browser_proxy(
        &self,
        proxy: Option<&ProxyRef>,
        deadline: Instant,
    ) -> Result<Option<BrowserProxy>, ScrapeError> {
        let Some(endpoint) = Exit::of_seed(proxy)? else {
            return Ok(None);
        };
        if endpoint.scheme == "http" {
            let upstream = Upstream::of(&endpoint)
                .map_err(|e| Failure::new(FailureReason::ProxyUnavailable, e))?;
            let forwarded = self
                .forward(upstream)
                .map_err(|e| ScrapeError::engine("proxy forwarder", e))?;
            forwarded.serves_until(deadline);
            return Ok(Some(BrowserProxy {
                server: forwarded.server(),
                forwarded: Some(forwarded),
            }));
        }
        if endpoint.has_credentials() {
            return Err(Failure::new(
                FailureReason::Engine,
                format!("browser cannot authenticate to {} proxies", endpoint.scheme),
            )
            .into());
        }
        Ok(Some(BrowserProxy {
            server: endpoint.server(),
            forwarded: None,
        }))
    }

    /// The running forwarder to `upstream`, started for its first holder.
    fn forward(&self, upstream: Upstream) -> std::io::Result<Forwarded> {
        let mut running = self.running.lock().expect("running lock");
        let forwarder = if let Some(held) = running.get_mut(&upstream) {
            held.holders += 1;
            held.forwarder.clone()
        } else {
            let forwarder = Arc::new(Forwarder::start(
                self.browser.local(),
                self.browser.clone(),
                upstream.clone(),
            )?);
            running.insert(
                upstream.clone(),
                Held {
                    forwarder: forwarder.clone(),
                    holders: 1,
                },
            );
            forwarder
        };
        Ok(Forwarded {
            forwarder,
            upstream,
            running: Arc::downgrade(&self.running),
        })
    }
}

/// The latest deadline of the steps a forwarder has served.
#[derive(Debug)]
struct Until(Mutex<Instant>);

impl Until {
    /// Raised to `deadline` when that is later.
    fn raise(&self, deadline: Instant) {
        let mut until = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *until = (*until).max(deadline);
    }

    /// The latest deadline now.
    fn at(&self) -> Instant {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One forwarder, listening until dropped; dropping it cuts every connection it carries.
struct Forwarder {
    addr: SocketAddr,
    failures: Arc<Failures>,
    ways: Arc<Ways>,
    until: Arc<Until>,
    _accept: AbortOnDrop<()>,
    _stop: DropGuard,
}

impl Forwarder {
    fn start(bind: IpAddr, browser: BrowserAddress, upstream: Upstream) -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind((bind, 0))?;
        listener.set_nonblocking(true)?;
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let addr = listener.local_addr()?;
        let failures = Arc::new(Failures::default());
        let ways = Arc::new(Ways::default());
        let until = Arc::new(Until(Mutex::new(Instant::now())));
        let stop = CancellationToken::new();
        let route = Arc::new(serve::Route {
            upstream,
            browser,
            until: until.clone(),
            failures: failures.clone(),
            ways: ways.clone(),
            stop: stop.clone(),
        });
        let accept = tokio::spawn(serve::accept(listener, route));
        Ok(Self {
            addr,
            failures,
            ways,
            until,
            _accept: AbortOnDrop(accept),
            _stop: stop.drop_guard(),
        })
    }
}

/// A browser context's hold on a forwarder.
pub(crate) struct Forwarded {
    forwarder: Arc<Forwarder>,
    upstream: Upstream,
    running: Weak<Running>,
}

impl std::fmt::Debug for Forwarded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Forwarded")
            .field("upstream", &self.upstream)
            .field("running", &self.running)
            .finish_non_exhaustive()
    }
}

impl Forwarded {
    /// The forwarder's URL as a browser is given it.
    pub(crate) fn server(&self) -> String {
        format!("http://{}", self.forwarder.addr)
    }

    /// The holder serves a step until `deadline`: the forwarder waits for its upstream until then
    /// at least.
    pub(crate) fn serves_until(&self, deadline: Instant) {
        self.forwarder.until.raise(deadline);
    }

    /// The failure of the upstream since `since` for the request a browser makes through it to
    /// `url`.
    pub(crate) fn failure_for(&self, url: &str, since: Instant) -> Option<ScrapeError> {
        let target = target_of(url)?;
        let failure = self.forwarder.failures.latest(&target, since)?;
        Some(failure.into_error(&target))
    }

    /// The step of `notes` watches its way to `url`'s site through the forwarder until the watch
    /// is dropped: it stands at its exit while the upstream opens a tunnel there.
    pub(crate) fn watch_way(&self, url: &str, notes: &EngineNotes) -> Option<WayWatch> {
        Some(self.forwarder.ways.watch(target_of(url)?, notes.clone()))
    }
}

/// `url`'s `host:port`, as a `CONNECT` to it names it.
fn target_of(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    Some(format!(
        "{}:{}",
        url.host_str()?,
        url.port_or_known_default()?
    ))
}

impl Drop for Forwarded {
    fn drop(&mut self) {
        let Some(running) = self.running.upgrade() else {
            return;
        };
        let mut running = running.lock().expect("running lock");
        if let Some(held) = running.get_mut(&self.upstream) {
            held.holders -= 1;
            if held.holders == 0 {
                running.remove(&self.upstream);
            }
        }
    }
}

#[cfg(test)]
include!("../../../tests/support/net/forward/running.rs");
