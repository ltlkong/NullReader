//! The stored bodies: each in storage under the key the scraper that brought it makes
//! ([`nr_shared::storage::key::resource`], `r/<yyyymmdd>/` and the SHA-256 of its decoded bytes),
//! stored and read through the worker's blob route ([`BodyStorage`]).

use std::fmt::Write as _;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use nr_shared::api::client::ClientError;
use nr_shared::error::chain;
use nr_shared::storage::WorkerClient;
use sha2::{Digest as _, Sha256};

/// Where the bodies are stored and read.
#[async_trait]
pub trait BodyStorage: Send + Sync + 'static {
    /// Store `body` under `key`.
    async fn put(&self, key: &str, body: Bytes) -> Result<(), String>;

    /// The body under `key`; none when nothing is there.
    async fn get(&self, key: &str) -> Result<Option<Bytes>, String>;
}

/// The worker's blob route: the worker stores a body as it does any object, and does not judge it.
#[async_trait]
impl BodyStorage for WorkerClient {
    async fn put(&self, key: &str, body: Bytes) -> Result<(), String> {
        let body = futures::stream::once(std::future::ready(Ok::<_, std::io::Error>(body)));
        self.put_blob(key, "application/octet-stream", body)
            .await
            .map(|_| ())
            .map_err(|e| chain(&e).to_string())
    }

    async fn get(&self, key: &str) -> Result<Option<Bytes>, String> {
        match self.get_blob(key).await {
            Ok(resp) => resp
                .bytes()
                .await
                .map(Some)
                .map_err(|e| chain(&e).to_string()),
            Err(ClientError::Api { status: 404, .. }) => Ok(None),
            Err(e) => Err(chain(&e).to_string()),
        }
    }
}

/// Maximum time to read a stored body before sending the request instead.
pub(super) const READ_TIME: Duration = Duration::from_secs(1);

/// The SHA-256 of `body`, in lower-case hex: what names the body.
pub(super) fn digest(body: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(body) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// The body stored under `key`, when its bytes hash to `expected`, read within `READ_TIME`.
pub(super) async fn read(storage: &dyn BodyStorage, key: &str, expected: &str) -> Option<Bytes> {
    match tokio::time::timeout(READ_TIME, storage.get(key)).await {
        Ok(Ok(Some(body))) if digest(&body) == expected => Some(body),
        Ok(Ok(Some(_))) => {
            tracing::warn!(key, "a stored body is not the bytes its key names");
            None
        }
        Ok(Ok(None)) => None,
        Ok(Err(err)) => {
            tracing::debug!(key, error = %err, "a stored body was not read");
            None
        }
        Err(_) => {
            tracing::debug!(key, "a stored body was not read in time");
            None
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/engine/requests/resources/bodies.rs"]
mod tests;
