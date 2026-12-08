//! The single accept loop for the engines' local endpoints (relay, forwarders, capture).

use std::future::Future;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use arc_swap::ArcSwap;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

/// The address a browser or a renderer connects from: the one the connection to it was made to,
/// loopback for a browser this process started. An endpoint that sends through a step's exit (the
/// relay, a forwarder) takes connections from it alone, so no one else on that network goes out
/// through the exit. With it, this process's own end of that connection: the interface the
/// browser reaches this process on, where a heavy browser's local endpoints listen.
#[derive(Debug, Clone)]
pub struct BrowserAddress(Arc<ArcSwap<Ends>>);

/// The two ends of the connection to a browser.
#[derive(Debug)]
struct Ends {
    /// The browser's.
    browser: IpAddr,
    /// This process's.
    local: IpAddr,
}

impl BrowserAddress {
    /// Reached at `ip`, from loopback.
    pub(crate) fn new(ip: IpAddr) -> Self {
        Self(Arc::new(ArcSwap::from_pointee(Ends {
            browser: ip.to_canonical(),
            local: Ipv4Addr::LOCALHOST.into(),
        })))
    }

    /// It is now reached at `ip` (one found again may have moved).
    pub(crate) fn set(&self, ip: IpAddr) {
        self.reached(ip, self.local());
    }

    /// It is now reached at `ip` from `local`, this process's interface that reaches it.
    pub(crate) fn reached(&self, ip: IpAddr, local: IpAddr) {
        self.0.store(Arc::new(Ends {
            browser: ip.to_canonical(),
            local: local.to_canonical(),
        }));
    }

    /// This process's interface the browser reaches it on.
    pub(crate) fn local(&self) -> IpAddr {
        self.0.load().local
    }

    /// Whether a connection from `peer` is its.
    fn admits(&self, peer: IpAddr) -> bool {
        peer.to_canonical() == self.0.load().browser
    }
}

impl Default for BrowserAddress {
    fn default() -> Self {
        Self::new(Ipv4Addr::LOCALHOST.into())
    }
}

/// Serve each connection `listener` takes with `connection`, until the listener fails: from
/// `from` alone when given (any other is closed with nothing read or sent), else from anyone.
pub(crate) async fn serve<F, C>(
    listener: TcpListener,
    endpoint: &'static str,
    from: Option<BrowserAddress>,
    connection: F,
) where
    F: Fn(TcpStream) -> C,
    C: Future<Output = ()> + Send + 'static,
{
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((_, peer)) if from.as_ref().is_some_and(|from| !from.admits(peer.ip())) => {
                    tracing::warn!(endpoint, %peer, "a connection from another than the browser it serves was refused");
                }
                Ok((stream, _)) => {
                    connections.spawn(connection(stream));
                }
                Err(err) if given_up(err.kind()) => {
                    tracing::debug!(endpoint, error = %nr_shared::error::chain(&err), "a connection was given up before it was taken");
                }
                Err(err) => {
                    tracing::error!(
                        endpoint,
                        error = %nr_shared::error::chain(&err),
                        "the listener cannot take connections and is closed; those it took run on"
                    );
                    break;
                }
            },
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
        }
    }
    drop(listener);
    while connections.join_next().await.is_some() {}
}

/// An accept failed by its client.
fn given_up(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::ConnectionAborted
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionRefused
            | ErrorKind::Interrupted
    )
}

#[cfg(test)]
#[path = "../../../tests/unit/net/accept/mod.rs"]
mod tests;
