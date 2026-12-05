//! One shared `wreq` client; per step a session with the browser it presents, its proxy, cookie jar
//! and deadline.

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
use std::time::Duration;

use nr_scraper::interfaces::bundle::BrowserIdentity;
use nr_scraper::interfaces::helpers::proxy_url;
use nr_scraper::interfaces::tool::{HttpClient, HttpSession};
use nr_scraper::interfaces::{FetchContext, ScrapeError};
use nr_shared::model::{Failure, FailureReason};

use self::cookies::SessionJar;
use self::session::WreqSession;
use self::transport::Transports;

/// Idle kept-alive connections are closed after this.
const POOL_IDLE: Duration = Duration::from_secs(90);

/// The light scraper's HTTP client ([`HttpClient`]).
pub(crate) struct WreqClient {
    client: wreq::Client,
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
    /// [`wreq::Error`] when the client cannot be built.
    pub(crate) fn new() -> anyhow::Result<Self> {
        Ok(Self {
            client: Self::builder().build()?,
        })
    }

    fn builder() -> wreq::ClientBuilder {
        // One client (and connection pool) for the process.
        wreq::Client::builder()
            // As far as a browser follows them.
            .redirect(wreq::redirect::Policy::limited(
                nr_scraper::interfaces::client::MOST_REDIRECTS,
            ))
            // Ignore HTTP(S)_PROXY from the environment: proxies come from the plan only.
            .no_proxy()
            .pool_max_idle_per_host(32)
            .pool_idle_timeout(POOL_IDLE)
            .tcp_nodelay(true)
            .gzip(true)
            .brotli(true)
            .zstd(true)
            .deflate(true)
    }

    fn emulation(identity: &BrowserIdentity) -> Option<wreq::Emulation> {
        let profile = Transports::get().find(&identity.transport)?;
        Some(transport::emulation(
            profile,
            identity.transport.http2.headers_priority,
        ))
    }
}

impl HttpClient for WreqClient {
    fn keep_alive(&self) -> Duration {
        POOL_IDLE
    }

    fn presents(&self, identity: &BrowserIdentity) -> bool {
        Self::emulation(identity).is_some()
    }

    fn session(
        &self,
        ctx: &FetchContext,
        identity: &BrowserIdentity,
    ) -> Result<Arc<dyn HttpSession>, ScrapeError> {
        let emulation = Self::emulation(identity).ok_or_else(|| {
            Failure::new(
                FailureReason::Engine,
                format!("the wreq client cannot present {}", identity.describe()),
            )
        })?;
        let jar = match &ctx.session {
            Some(session) => SessionJar::holding(session.cookies(), &session.manifest.origin)
                .map_err(|err| Failure::new(FailureReason::Engine, err))?,
            None => SessionJar::default(),
        };
        // `local` seeds (and steps without one) connect directly.
        let proxy = proxy_url(ctx.proxy())?
            .map(|url| {
                wreq::Proxy::all(url).map_err(|e| {
                    Failure::new(
                        FailureReason::ProxyUnavailable,
                        format!("invalid proxy url: {e}"),
                    )
                })
            })
            .transpose()?;
        Ok(Arc::new(WreqSession::new(
            self.client.clone(),
            emulation,
            Arc::new(jar),
            proxy,
            ctx.deadline,
        )))
    }
}
