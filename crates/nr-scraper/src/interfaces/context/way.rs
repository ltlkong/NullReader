//! A step's way through its exit: told while its proxy opens a connection to the site, so the step
//! that goes late or stops meanwhile is known to have stood at its exit ([`super::Noted::at_exit`]).

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use super::EngineNotes;

tokio::task_local! {
    /// The notes of the step whose request is being sent ([`EngineNotes::sending`]).
    static SENDING: EngineNotes;
}

/// A way through a step's exit being opened ([`EngineNotes::opening_way`]), until dropped.
#[derive(Debug)]
pub(crate) struct WayOpening(pub(super) EngineNotes);

impl WayOpening {
    /// The way is open: the step no longer stands at its exit for it, and its bound at its exit no
    /// longer holds ([`super::Noted::way_opened`]).
    pub(crate) fn opened(self) {
        self.0.lock().way_opened = true;
    }
}

impl Drop for WayOpening {
    fn drop(&mut self) {
        let mut noted = self.0.lock();
        noted.opening_ways = noted.opening_ways.saturating_sub(1);
    }
}

impl EngineNotes {
    /// Send a request of the step through its exit's proxy: each connection a client's
    /// [`WayLayer`] opens for it meanwhile is noted while it is opened.
    pub async fn sending<F: Future>(&self, request: F) -> F::Output {
        SENDING.scope(self.clone(), request).await
    }
}

/// A client's connector layer: the connection it opens for a step's request sent through its exit
/// ([`EngineNotes::sending`]) is that step's way being opened, until it is open or given up. For a
/// light client its connector covers the proxy's connection, its tunnel and the site's TLS
/// handshake through it alike, so its way is open once the connection is made.
#[derive(Debug, Clone, Copy, Default)]
pub struct WayLayer;

impl<S> tower::Layer<S> for WayLayer {
    type Service = Way<S>;

    fn layer(&self, inner: S) -> Way<S> {
        Way(inner)
    }
}

/// The connector of [`WayLayer`].
#[derive(Debug, Clone)]
pub struct Way<S>(S);

impl<S, R> tower::Service<R> for Way<S>
where
    S: tower::Service<R>,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.0.poll_ready(cx)
    }

    fn call(&mut self, request: R) -> Self::Future {
        // Called where the step's request is sent; a connection opened elsewhere is no step's.
        let opening = SENDING.try_with(EngineNotes::opening_way).ok();
        let connecting = self.0.call(request);
        Box::pin(async move {
            let open = connecting.await;
            match opening {
                Some(opening) if open.is_ok() => opening.opened(),
                opening => drop(opening),
            }
            open
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/interfaces/context/way.rs"]
mod tests;
