//! The worker's storage and session-pool API, as its client calls it.

use bytes::Bytes;
use futures::Stream;

use super::{StoredBlob, StoredBundle};
use crate::api::client::{ClientError, api_error};
use crate::api::paths;

/// The worker's storage and session-pool API.
#[derive(Debug, Clone)]
pub struct WorkerClient {
    http: reqwest::Client,
    base: String,
}

impl WorkerClient {
    /// A client of the worker at `base_url`, making its calls with `http`.
    pub fn new(http: reqwest::Client, base_url: &str) -> Self {
        Self {
            http,
            base: paths::base(base_url).to_string(),
        }
    }

    /// A call that did not complete.
    pub fn transport(&self, source: reqwest::Error) -> ClientError {
        ClientError::Transport {
            base: self.base.clone(),
            source,
        }
    }

    /// Stream an object into storage under a key the caller generated (see [`super::key`]).
    ///
    /// # Errors
    /// [`ClientError::Transport`] when the request fails or the answer does not read as a
    /// [`StoredBlob`].
    pub async fn put_blob<S, E>(
        &self,
        storage_key: &str,
        content_type: &str,
        body: S,
    ) -> Result<StoredBlob, ClientError>
    where
        S: Stream<Item = Result<Bytes, E>> + Send + 'static,
        E: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let resp = self
            .http
            .put(format!(
                "{}{}",
                self.base,
                paths::internal_blob(storage_key)
            ))
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(reqwest::Body::wrap_stream(body))
            .send()
            .await
            .map_err(|e| self.transport(e))?;
        check(&self.base, resp)
            .await?
            .json()
            .await
            .map_err(|e| self.transport(e))
    }

    /// Open an object for streaming read, wherever it currently lives.
    ///
    /// # Errors
    /// [`ClientError::Transport`] when the request fails.
    pub async fn get_blob(&self, storage_key: &str) -> Result<reqwest::Response, ClientError> {
        let resp = self
            .http
            .get(format!(
                "{}{}",
                self.base,
                paths::internal_blob(storage_key)
            ))
            .send()
            .await
            .map_err(|e| self.transport(e))?;
        check(&self.base, resp).await
    }

    /// Whether an object is stored under `storage_key`, wherever it currently lives: asked of its
    /// metadata alone.
    ///
    /// # Errors
    /// [`ClientError::Transport`] when the request fails; the worker's error when it answers
    /// neither found nor not found.
    pub async fn head_blob(&self, storage_key: &str) -> Result<bool, ClientError> {
        let resp = self
            .http
            .head(format!(
                "{}{}",
                self.base,
                paths::internal_blob(storage_key)
            ))
            .send()
            .await
            .map_err(|e| self.transport(e))?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(false);
        }
        check(&self.base, resp).await.map(|_| true)
    }

    /// Store a session bundle under the key the caller generated ([`super::key::session`]), to be
    /// kept `keep_ms`.
    ///
    /// # Errors
    /// [`ClientError::Transport`] when the request fails or the answer does not read as a
    /// [`StoredBundle`].
    pub async fn put_session(
        &self,
        storage_key: &str,
        keep_ms: u64,
        bundle: Bytes,
    ) -> Result<StoredBundle, ClientError> {
        let resp = self
            .http
            .put(format!(
                "{}{}",
                self.base,
                paths::internal_session(storage_key)
            ))
            .query(&[("keep_ms", keep_ms.to_string())])
            .body(bundle)
            .send()
            .await
            .map_err(|e| self.transport(e))?;
        check(&self.base, resp)
            .await?
            .json()
            .await
            .map_err(|e| self.transport(e))
    }
}

/// Turn a non-2xx response into an error that carries the service's error body.
async fn check(base: &str, resp: reqwest::Response) -> Result<reqwest::Response, ClientError> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status().as_u16();
    let raw = resp.text().await.map_err(|source| ClientError::Transport {
        base: base.to_string(),
        source,
    })?;
    Err(api_error(status, &raw))
}

#[cfg(test)]
#[path = "../../tests/unit/storage/client.rs"]
mod tests;
