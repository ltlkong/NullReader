//! One visitor's connections: a `wreq` client of its own, its connection pool and the TLS sessions
//! it may resume, which no other visitor shares. The light engine keeps them between the visitor's
//! steps (2026-12-07), a warm state while one of them is open: the client runs each
//! connection as a task of its own, which ends when the connection closes ([`Background`]).

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::{Context, Poll};

use futures::future::BoxFuture;
use nr_scraper::interfaces::bundle::BrowserIdentity;
use nr_scraper::interfaces::helpers::proxy_url;
use nr_scraper::interfaces::tool::{Connections, HttpSession};
use nr_scraper::interfaces::{FetchContext, ScrapeError};
use nr_shared::model::{Failure, FailureReason};
use tokio::sync::watch;
use tower::{BoxError, Layer, Service};

use super::cookies::{SessionJar, now_secs};
use super::session::WreqSession;

/// What a client holds apart from its connections, at most.
const CLIENT_BYTES: u64 = 16 << 10;

/// What one connection holds, its TLS state and buffers, at most.
const CONNECTION_BYTES: u64 = 96 << 10;

/// Nothing was sent: no connection is open to send it on, and none may be made
/// ([`nr_scraper::interfaces::tool::HttpRequest::kept_only`]).
#[derive(Debug)]
pub(super) struct NotKept;

impl std::fmt::Display for NotKept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no connection is kept to send it on")
    }
}

impl std::error::Error for NotKept {}

/// What the client's connector is told, and what it counts.
#[derive(Debug)]
pub(super) struct Guard {
    /// While set, no connection is made: a request goes out on one already open, or fails.
    kept_only: AtomicBool,
    /// The connections made.
    made: AtomicU64,
    /// The client's tasks running ([`Background`]): none, none of its connections is open.
    running: watch::Sender<usize>,
}

impl Default for Guard {
    fn default() -> Self {
        Self {
            kept_only: AtomicBool::new(false),
            made: AtomicU64::new(0),
            running: watch::Sender::new(0),
        }
    }
}

impl Guard {
    /// No connection is made until what this returns is dropped.
    pub(super) fn kept_only(self: &Arc<Self>) -> KeptOnly {
        self.kept_only.store(true, Ordering::SeqCst);
        KeptOnly(self.clone())
    }
}

/// While held, no connection is made ([`Guard::kept_only`]).
pub(super) struct KeptOnly(Arc<Guard>);

impl Drop for KeptOnly {
    fn drop(&mut self) {
        self.0.kept_only.store(false, Ordering::SeqCst);
    }
}

/// The client's connector, each connection made through the [`Guard`].
#[derive(Clone)]
struct Guarded(Arc<Guard>);

impl<S> Layer<S> for Guarded {
    type Service = GuardedConnector<S>;

    fn layer(&self, inner: S) -> Self::Service {
        GuardedConnector {
            inner,
            guard: self.0.clone(),
        }
    }
}

/// Makes a connection by its inner connector unless its [`Guard`] says none may be made.
#[derive(Clone)]
struct GuardedConnector<S> {
    inner: S,
    guard: Arc<Guard>,
}

impl<S, R> Service<R> for GuardedConnector<S>
where
    S: Service<R, Error = BoxError>,
    S::Response: Send + 'static,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = BoxError;
    type Future = BoxFuture<'static, Result<S::Response, BoxError>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), BoxError>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: R) -> Self::Future {
        if self.guard.kept_only.load(Ordering::SeqCst) {
            return Box::pin(std::future::ready(Err(NotKept.into())));
        }
        self.guard.made.fetch_add(1, Ordering::Relaxed);
        Box::pin(self.inner.call(request))
    }
}

/// The client's executor, each task it runs counted in its [`Guard`] while it runs. The client runs
/// every connection it opens as such a task, its dispatcher, which ends once the connection closes:
/// its proxy or its site closed it (an idle HTTP/1 connection reads the close at once, an HTTP/2
/// one its `GOAWAY` or close), it failed, or the client let it go. Its other tasks are a request's
/// or a connection's being made, and end with them. So none running is none open, told by the
/// connections' own end.
#[derive(Clone)]
struct Background(Arc<Guard>);

impl<F> wreq_proto::rt::Executor<F> for Background
where
    F: Future<Output = ()> + Send + 'static,
{
    fn execute(&self, task: F) {
        let running = Running::new(&self.0);
        tokio::spawn(async move {
            let _running = running;
            task.await;
        });
    }
}

/// One task of the client counted running until dropped.
struct Running(Arc<Guard>);

impl Running {
    fn new(guard: &Arc<Guard>) -> Self {
        guard.running.send_modify(|n| *n += 1);
        Self(guard.clone())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.send_modify(|n| *n -= 1);
    }
}

/// One visitor's connections ([`Connections`]).
pub(super) struct WreqConnections {
    client: wreq::Client,
    guard: Arc<Guard>,
}

impl WreqConnections {
    /// A new visitor's: none open, and no TLS session to resume.
    pub(super) fn new(builder: wreq::ClientBuilder) -> Result<Self, wreq::Error> {
        let guard = Arc::new(Guard::default());
        let client = builder
            .connector_layer(Guarded(guard.clone()))
            .executor(Background(guard.clone()))
            .build()?;
        Ok(Self { client, guard })
    }
}

impl Connections for WreqConnections {
    fn session(
        &self,
        ctx: &FetchContext,
        identity: &BrowserIdentity,
    ) -> Result<Arc<dyn HttpSession>, ScrapeError> {
        let emulation = super::emulation(identity).ok_or_else(|| {
            Failure::new(
                FailureReason::Engine,
                format!("the wreq client cannot present {}", identity.describe()),
            )
        })?;
        let jar = match &ctx.session {
            Some(session) => SessionJar::holding(
                session.cookies(),
                &session.manifest.origin,
                now_secs(&ctx.clock),
            )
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
            self.guard.clone(),
            emulation,
            Arc::new(jar),
            proxy,
            ctx.deadline,
            ctx.clock,
        )))
    }

    /// Its client, and every connection it made at what one holds at most, open or closed since.
    fn bytes(&self) -> u64 {
        CLIENT_BYTES + self.guard.made.load(Ordering::Relaxed) * CONNECTION_BYTES
    }

    /// Once none of the client's tasks runs ([`Background`]); or once its [`Guard`] is gone with
    /// the client and every task of it.
    fn closed(&self) -> BoxFuture<'static, ()> {
        let mut running = self.guard.running.subscribe();
        Box::pin(async move {
            // Its sender gone, nothing of the client runs.
            let _ = running.wait_for(|n| *n == 0).await;
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/wreq/fetch/connections.rs"]
mod tests;
