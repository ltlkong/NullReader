//! Where a parent's turn reads what its children brought and writes its list (a map's, a search's).

/// The worker's storage in memory, for the tests of every parent's module and the intake's.
#[cfg(test)]
#[path = "../../../tests/support/services/parent/files.rs"]
pub(crate) mod sample;

use std::convert::Infallible;

use async_trait::async_trait;
use bytes::Bytes;
use nr_shared::api::client::ClientError;
use nr_shared::model::{Artifact, Format, FormatSpec, TaskId};
use nr_shared::storage::{self, StoredBlob, WorkerClient};
use serde::de::DeserializeOwned;

/// The storage the planner reads and writes by storage key: a parent's children's files and its
/// list, and whether a stored page a cached route takes is still there.
#[async_trait]
pub(crate) trait Files: Send + Sync {
    /// The object stored under `key`, whole.
    async fn read(&self, key: &str) -> Result<Bytes, ClientError>;

    /// Whether an object is stored under `key`.
    async fn present(&self, key: &str) -> Result<bool, ClientError>;

    /// Stores `body` under `key`, of `content_type`.
    async fn write(
        &self,
        key: &str,
        content_type: &str,
        body: Bytes,
    ) -> Result<StoredBlob, ClientError>;
}

#[async_trait]
impl Files for WorkerClient {
    async fn read(&self, key: &str) -> Result<Bytes, ClientError> {
        self.get_blob(key)
            .await?
            .bytes()
            .await
            .map_err(|e| self.transport(e))
    }

    async fn present(&self, key: &str) -> Result<bool, ClientError> {
        self.head_blob(key).await
    }

    async fn write(
        &self,
        key: &str,
        content_type: &str,
        body: Bytes,
    ) -> Result<StoredBlob, ClientError> {
        let body = futures::stream::once(async move { Ok::<_, Infallible>(body) });
        self.put_blob(key, content_type, body).await
    }
}

/// Why an artifact a child stored could not be read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ReadError {
    /// It could not be read.
    #[error("{key} could not be read")]
    Read {
        key: String,
        #[source]
        source: ClientError,
    },
    /// It is not of its format's shape.
    #[error("{key} is not of the shape of {format}")]
    Shape {
        key: String,
        format: Format,
        #[source]
        source: serde_json::Error,
    },
}

/// The JSON artifact under `key`, of `format`, as `T`.
///
/// # Errors
/// [`ReadError`]: it cannot be read, or is not of its format's shape.
pub(crate) async fn read<T: DeserializeOwned>(
    files: &dyn Files,
    key: &str,
    format: &Format,
) -> Result<T, ReadError> {
    let body = files.read(key).await.map_err(|source| ReadError::Read {
        key: key.to_owned(),
        source,
    })?;
    serde_json::from_slice(&body).map_err(|source| ReadError::Shape {
        key: key.to_owned(),
        format: format.clone(),
        source,
    })
}

/// Stores `body`, task `task`'s artifact of `spec` (a parent's list), under a key of its own.
///
/// # Errors
/// The worker's, when it could not be stored.
pub(crate) async fn store(
    files: &dyn Files,
    task: TaskId,
    spec: &FormatSpec,
    body: Vec<u8>,
) -> Result<Artifact, ClientError> {
    let key = storage::key::task_artifact(task, spec);
    let stored = files
        .write(&key, &spec.content_type, Bytes::from(body))
        .await?;
    Ok(Artifact {
        format: spec.format.clone(),
        storage_key: stored.storage_key,
        size: stored.size,
        content_type: spec.content_type.to_string(),
    })
}
