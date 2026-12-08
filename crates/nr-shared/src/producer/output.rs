use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use futures::Stream;
use tokio::sync::mpsc;

use crate::api::client::ClientError;
use crate::content;
use crate::model::{Artifact, FormatSpec, StepId, StoredSheet, StoredSnapshot, TaskId};
use crate::storage::{self, WorkerClient};

enum Piece {
    Chunk(Bytes),
    Done,
}

/// The read side of a file went away: nothing written now is read.
#[derive(Debug, thiserror::Error)]
#[error("output closed")]
pub struct OutputClosed;

/// Write side of one file a producer outputs.
#[derive(Debug, Clone)]
pub struct FileSink(mpsc::Sender<Piece>);

/// Read side of a [`FileSink`]: its chunks, then the end, or an error if the file was not finished.
#[derive(Debug)]
pub struct FileStream(Option<mpsc::Receiver<Piece>>);

/// A file passed chunk by chunk, at most `depth` chunks in flight.
pub fn file_channel(depth: usize) -> (FileSink, FileStream) {
    let (tx, rx) = mpsc::channel(depth);
    (FileSink(tx), FileStream(Some(rx)))
}

impl FileSink {
    /// Send the next chunk of the file, waiting while the reader is behind.
    ///
    /// # Errors
    /// [`OutputClosed`] when the read side went away.
    pub async fn write(&self, chunk: impl Into<Bytes>) -> Result<(), OutputClosed> {
        let chunk = chunk.into();
        if chunk.is_empty() {
            return Ok(());
        }
        self.0
            .send(Piece::Chunk(chunk))
            .await
            .map_err(|_| OutputClosed)
    }

    /// `write` from a blocking thread.
    ///
    /// # Errors
    /// [`OutputClosed`] when the read side went away.
    pub fn blocking_write(&self, chunk: impl Into<Bytes>) -> Result<(), OutputClosed> {
        let chunk = chunk.into();
        if chunk.is_empty() {
            return Ok(());
        }
        self.0
            .blocking_send(Piece::Chunk(chunk))
            .map_err(|_| OutputClosed)
    }

    /// Mark the file complete.
    pub async fn finish(&self) {
        let _ = self.0.send(Piece::Done).await;
    }
}

impl Stream for FileStream {
    type Item = Result<Bytes, io::Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(rx) = self.0.as_mut() else {
            return Poll::Ready(None);
        };
        match rx.poll_recv(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Some(Piece::Chunk(chunk))) => Poll::Ready(Some(Ok(chunk))),
            Poll::Ready(Some(Piece::Done)) => {
                self.0 = None;
                Poll::Ready(None)
            }
            Poll::Ready(None) => {
                self.0 = None;
                Poll::Ready(Some(Err(io::Error::other(
                    "output aborted before completion",
                ))))
            }
        }
    }
}

/// The one way a producer stores an output file.
#[derive(Debug, Clone)]
pub struct OutputStore {
    worker: WorkerClient,
}

impl OutputStore {
    /// A store that sends the files to the worker behind `worker`.
    pub fn new(worker: WorkerClient) -> Self {
        Self { worker }
    }

    /// Store the file of `format` a step produced.
    ///
    /// # Errors
    /// [`ClientError::Transport`] when the request fails or the worker's answer does not read.
    pub async fn store<S, E>(
        &self,
        task: TaskId,
        step: StepId,
        format: &FormatSpec,
        body: S,
    ) -> Result<Artifact, ClientError>
    where
        S: Stream<Item = Result<Bytes, E>> + Send + 'static,
        E: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let key = storage::key::artifact(task, step, format);
        let stored = self
            .worker
            .put_blob(&key, &format.content_type, body)
            .await?;
        Ok(Artifact {
            format: format.format.clone(),
            storage_key: stored.storage_key,
            size: stored.size,
            content_type: format.content_type.to_string(),
        })
    }

    /// Store the snapshot `html` a step's capture `name` took, the `index`th it took.
    ///
    /// # Errors
    /// As [`OutputStore::store`].
    pub async fn store_snapshot(
        &self,
        task: TaskId,
        step: StepId,
        index: usize,
        name: &str,
        html: Bytes,
    ) -> Result<StoredSnapshot, ClientError> {
        let key = storage::key::snapshot(task, step, index);
        let body = futures::stream::once(async move { Ok::<_, io::Error>(html) });
        let stored = self
            .worker
            .put_blob(&key, content::SERIALISED_PAGE, body)
            .await?;
        Ok(StoredSnapshot {
            name: name.to_string(),
            storage_key: stored.storage_key,
            size: stored.size,
        })
    }

    /// Store the style sheet at `url` a step's page links to, its `body` as it came, the `index`th
    /// the step stores.
    ///
    /// # Errors
    /// As [`OutputStore::store`].
    pub async fn store_sheet(
        &self,
        task: TaskId,
        step: StepId,
        index: usize,
        url: &str,
        body: Bytes,
    ) -> Result<StoredSheet, ClientError> {
        let key = storage::key::sheet(task, step, index);
        let body = futures::stream::once(async move { Ok::<_, io::Error>(body) });
        let stored = self
            .worker
            .put_blob(&key, content::STYLE_SHEET, body)
            .await?;
        Ok(StoredSheet {
            url: url.to_string(),
            storage_key: stored.storage_key,
            size: stored.size,
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/producer/output.rs"]
mod tests;
