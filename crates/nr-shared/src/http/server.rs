use std::net::SocketAddr;

use axum::Router;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

/// Bind the service's listener.
///
/// # Errors
/// [`std::io::Error`] when the address cannot be bound, or the bound address cannot be read.
pub async fn bind(addr: SocketAddr) -> std::io::Result<TcpListener> {
    let listener = TcpListener::bind(addr).await?;
    tracing::info!(addr = %listener.local_addr()?, "listening");
    Ok(listener)
}

/// Serve until `shutdown` fires, then let in-flight requests finish.
///
/// # Errors
/// None in practice: axum's server handles a failed connection itself and ends with success once
/// shut down.
pub async fn serve(
    app: Router,
    listener: TcpListener,
    shutdown: CancellationToken,
) -> std::io::Result<()> {
    axum::serve(listener, app)
        .with_graceful_shutdown(async move { shutdown.cancelled().await })
        .await
}
