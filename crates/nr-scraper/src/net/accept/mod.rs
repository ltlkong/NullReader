//! The single accept loop for the engines' local endpoints (relay, forwarders, capture).

use std::future::Future;
use std::io::ErrorKind;

use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

/// Serve each connection `listener` takes with `connection`, until the listener fails.
pub(crate) async fn serve<F, C>(listener: TcpListener, endpoint: &'static str, connection: F)
where
    F: Fn(TcpStream) -> C,
    C: Future<Output = ()> + Send + 'static,
{
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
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
