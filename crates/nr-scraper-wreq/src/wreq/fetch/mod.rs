//! Per visitor a `wreq` client of its own, its connections ([`connections`]); per step a session on
//! them with the browser it presents, its proxy, cookie jar and deadline.

mod connections;
pub(super) mod cookies;
mod errors;
mod session;
mod transport;

/// What a client puts on the wire, and the light engine's request through this adaptor, for the
/// drift check's tests.
#[cfg(test)]
#[path = "../../../tests/support/wreq/fetch/mod.rs"]
mod wire;

#[cfg(test)]
#[path = "../../../tests/unit/wreq/fetch/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/live/wreq/fetch/mod.rs"]
mod live;

use std::sync::Arc;

use nr_scraper::interfaces::{ScrapeError, WayLayer};
use nr_scraper::interfaces::bundle::BrowserIdentity;
use nr_scraper::interfaces::tool::{Connections, HttpClient};

use self::connections::WreqConnections;
use self::transport::Transports;

/// The light scraper's HTTP client ([`HttpClient`]): a `wreq` client of its own for each new
/// visitor.
pub(crate) struct WreqClient {
    /// How each visitor's client is built.
    build: fn() -> wreq::ClientBuilder,
}

impl std::fmt::Debug for WreqClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WreqClient").finish_non_exhaustive()
    }
}

impl WreqClient {
    /// The client.
    ///
    /// # Errors
    /// [`wreq::Error`] when a visitor's client cannot be built: found at start, not at a step.
    pub(crate) fn new() -> anyhow::Result<Self> {
        Self::builder().build()?;
        Ok(Self {
            build: Self::builder,
        })
    }

    fn builder() -> wreq::ClientBuilder {
        wreq::Client::builder()
            // As far as a browser follows them.
            .redirect(wreq::redirect::Policy::limited(
                nr_scraper::interfaces::client::MOST_REDIRECTS,
            ))
            // Ignore HTTP(S)_PROXY from the environment: proxies come from the plan only.
            .no_proxy()
            .pool_max_idle_per_host(32)
            // A connection is kept until its proxy or its site closes it, or the light engine lets
            // the visitor go: no timer of the client's own (2026-12-07).
            .pool_idle_timeout(None)
            .tcp_nodelay(true)
            // A step's way through its exit's proxy is noted while it is opened.
            .connector_layer(WayLayer)
            .gzip(true)
            .brotli(true)
            .zstd(true)
            .deflate(true)
    }
}

/// What presents `identity`, if this client reproduces its transport.
fn emulation(identity: &BrowserIdentity) -> Option<wreq::Emulation> {
    let profile = Transports::get().find(&identity.transport)?;
    Some(transport::emulation(
        profile,
        identity.transport.http2.headers_priority,
    ))
}

impl HttpClient for WreqClient {
    fn presents(&self, identity: &BrowserIdentity) -> bool {
        emulation(identity).is_some()
    }

    fn connections(&self) -> Result<Arc<dyn Connections>, ScrapeError> {
        let connections = WreqConnections::new((self.build)())
            .map_err(|e| ScrapeError::engine("a visitor's http client", e))?;
        Ok(Arc::new(connections))
    }
}
