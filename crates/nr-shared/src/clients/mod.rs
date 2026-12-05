//! Typed HTTP clients for internal service APIs.

mod worker;

pub use worker::WorkerClient;

/// Why a call to another service's internal API failed.
pub use crate::api::client::ClientError;

/// Turn a non-2xx response into an error that carries the service's error body.
pub(crate) async fn check(
    base: &str,
    resp: reqwest::Response,
) -> Result<reqwest::Response, ClientError> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status().as_u16();
    let raw = resp.text().await.map_err(|source| ClientError::Transport {
        base: base.to_string(),
        source,
    })?;
    Err(crate::api::client::api_error(status, &raw))
}

/// Client tuned for many small concurrent internal calls, one per process and shared by all its
/// calls.
pub fn internal_http() -> reqwest::Client {
    internal_client(reqwest::redirect::Policy::default()).expect("build internal http client")
}

/// [`internal_http`] with the redirect policy `redirects` names.
///
/// # Errors
/// When the client cannot be built (its TLS backend cannot start).
pub fn internal_client(redirects: reqwest::redirect::Policy) -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(redirects)
        .pool_idle_timeout(std::time::Duration::from_secs(600))
        .tcp_nodelay(true)
        .connect_timeout(std::time::Duration::from_secs(3))
        .no_proxy()
        .build()
}

#[cfg(test)]
#[path = "../../tests/unit/clients/mod.rs"]
mod tests;
