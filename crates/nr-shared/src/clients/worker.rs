use bytes::Bytes;
use futures::Stream;

use super::{ClientError, check};
use crate::api::paths;
use crate::model::{StoredBlob, StoredBundle};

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
            base: base_url.trim_end_matches('/').to_string(),
        }
    }

    /// A call that did not complete.
    pub fn transport(&self, source: reqwest::Error) -> ClientError {
        ClientError::Transport {
            base: self.base.clone(),
            source,
        }
    }

    /// Stream an object into storage under a key the caller generated (see `storage_key`).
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

    /// Store a session bundle under the key the caller generated (`storage_key::session`), to be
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
