use bytes::Bytes;
use futures::stream::BoxStream;
use futures::{Stream, StreamExt, TryStreamExt};
use nr_shared::storage;
use object_store::buffered::BufWriter;
use object_store::path::Path;
use object_store::{Attribute, AttributeValue, Attributes, ObjectStoreExt};
use tokio::io::AsyncWriteExt;

use super::StorageSet;

/// Multipart part size / single-put threshold.
const WRITE_BUFFER: usize = 8 * 1024 * 1024;

/// Why an object was not stored.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PutError {
    /// Its body ended in an error before it was whole: its producer cut it off, and reports that
    /// itself.
    #[error("the body was cut off before it was whole")]
    CutOff(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// The store failed.
    #[error(transparent)]
    Store(#[from] anyhow::Error),
}

pub(crate) struct OpenBlob {
    pub content_type: String,
    pub size: u64,
    pub stream: BoxStream<'static, object_store::Result<Bytes>>,
}

#[derive(Clone)]
pub(crate) struct StorageService {
    storages: StorageSet,
}

impl StorageService {
    pub(crate) fn new(storages: StorageSet) -> Self {
        Self { storages }
    }

    pub(crate) fn storages(&self) -> &StorageSet {
        &self.storages
    }

    /// The local store an object is staged on, from its key.
    pub(crate) fn placed(&self, storage_key: &str) -> &str {
        match storage::key::task_of(storage_key) {
            Some(task_id) => self.placed_task(task_id),
            None => self.storages.pick_local(storage_key.as_bytes()),
        }
    }

    /// The local store task `id`'s artifacts are placed on.
    pub(crate) fn placed_task(&self, id: uuid::Uuid) -> &str {
        self.storages.pick_local(id.as_bytes())
    }

    /// Stream an object of `content_type` into its local staging store ([`Self::placed`]) and say
    /// how large it is.
    ///
    /// # Errors
    /// [`PutError::CutOff`] when the body ends in an error; [`PutError::Store`] when the store
    /// fails.
    pub(crate) async fn put<S, E>(
        &self,
        storage_key: &str,
        content_type: &str,
        mut body: S,
    ) -> Result<u64, PutError>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: std::error::Error + Send + Sync + 'static,
    {
        let storage_id = self.placed(storage_key);
        let store = self
            .storages
            .get(storage_id)
            .ok_or_else(|| anyhow::anyhow!("unknown store {storage_id}"))?;

        let mut writer = BufWriter::with_capacity(store, Path::from(storage_key), WRITE_BUFFER)
            .with_attributes(Attributes::from_iter([(
                Attribute::ContentType,
                AttributeValue::from(content_type.to_string()),
            )]));
        let mut size = 0u64;
        let streamed: Result<(), PutError> = async {
            while let Some(chunk) = body.next().await {
                let chunk = chunk.map_err(|err| PutError::CutOff(err.into()))?;
                size += chunk.len() as u64;
                writer.put(chunk).await.map_err(anyhow::Error::from)?;
            }
            Ok(())
        }
        .await;
        if let Err(err) = streamed {
            // Do not leave a half-written multipart upload behind.
            let _ = writer.abort().await;
            return Err(err);
        }
        // The last write: a writer shut down is not aborted any more.
        writer.shutdown().await.map_err(anyhow::Error::from)?;
        Ok(size)
    }

    /// Open an object for streaming read: from the local store its key places it on
    /// ([`Self::placed`]), or from the remote store once it has been moved there. No other store is
    /// asked: the local stores changing is a move of what they hold, not a way of reading.
    pub(crate) async fn open(&self, storage_key: &str) -> anyhow::Result<Option<OpenBlob>> {
        let placed = self.placed(storage_key);
        for storage_id in std::iter::once(placed).chain(self.storages.remote_id()) {
            let Some(store) = self.storages.get(storage_id) else {
                continue;
            };
            match store.get(&Path::from(storage_key)).await {
                Ok(result) => {
                    let size = result.meta.size;
                    // Every object is put with its content type.
                    let content_type = result
                        .attributes
                        .get(&Attribute::ContentType)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "{storage_key} on {storage_id} was stored without a content type"
                            )
                        })?
                        .to_string();
                    return Ok(Some(OpenBlob {
                        content_type,
                        size,
                        stream: result.into_stream(),
                    }));
                }
                // Not on this store: the next one.
                Err(object_store::Error::NotFound { .. }) => {}
                Err(err) => return Err(err.into()),
            }
        }
        Ok(None)
    }

    /// Whether an object is stored under `storage_key`, by its metadata on the stores [`Self::open`]
    /// reads it from, in the same order.
    pub(crate) async fn present(&self, storage_key: &str) -> anyhow::Result<bool> {
        let placed = self.placed(storage_key);
        for storage_id in std::iter::once(placed).chain(self.storages.remote_id()) {
            let Some(store) = self.storages.get(storage_id) else {
                continue;
            };
            match store.head(&Path::from(storage_key)).await {
                Ok(_) => return Ok(true),
                // Not on this store: the next one.
                Err(object_store::Error::NotFound { .. }) => {}
                Err(err) => return Err(err.into()),
            }
        }
        Ok(false)
    }

    /// Copy an object between stores as a stream, with the attributes stored with it.
    pub(super) async fn copy(&self, path: &Path, from: &str, to: &str) -> anyhow::Result<()> {
        let src = self
            .storages
            .get(from)
            .ok_or_else(|| anyhow::anyhow!("unknown store {from}"))?;
        let dst = self
            .storages
            .get(to)
            .ok_or_else(|| anyhow::anyhow!("unknown store {to}"))?;
        let source = src.get(path).await?;
        let attributes = source.attributes.clone();
        let mut stream = source.into_stream();
        let mut writer =
            BufWriter::with_capacity(dst, path.clone(), WRITE_BUFFER).with_attributes(attributes);
        let streamed: anyhow::Result<()> = async {
            while let Some(chunk) = stream.try_next().await? {
                writer.put(chunk).await?;
            }
            Ok(())
        }
        .await;
        if let Err(err) = streamed {
            // Do not leave a half-written multipart upload behind.
            let _ = writer.abort().await;
            return Err(err);
        }
        // The last write: a writer shut down is not aborted any more.
        writer.shutdown().await?;
        Ok(())
    }

    /// Delete every object under the days of `prefix` (`s/`, `r/`: its keys go on with
    /// `<yyyymmdd>/`, [`nr_shared::time::day_name`]) before `day` ([`nr_shared::time::day_of`]), on
    /// every store.
    pub(crate) async fn delete_days_before(&self, prefix: &str, day: u64) -> anyhow::Result<usize> {
        let mut deleted = 0;
        for under in self.local_prefixes_under(prefix).await? {
            let of = under
                .strip_prefix(prefix)
                .and_then(|rest| nr_shared::time::day_named(rest.trim_end_matches('/')));
            if of.is_some_and(|of| of < day) {
                deleted += self.delete_under(&under).await?;
            }
        }
        Ok(deleted)
    }

    /// The prefixes one level under `prefix` on the local stores, each once.
    async fn local_prefixes_under(&self, prefix: &str) -> anyhow::Result<Vec<String>> {
        let under = Path::from(prefix);
        let mut found = std::collections::BTreeSet::new();
        for id in self.storages.local_ids() {
            let store = self
                .storages
                .get(id)
                .ok_or_else(|| anyhow::anyhow!("unknown store {id}"))?;
            let listed = store.list_with_delimiter(Some(&under)).await?;
            found.extend(listed.common_prefixes.iter().map(|p| format!("{p}/")));
        }
        Ok(found.into_iter().collect())
    }

    /// Delete every object under `prefix` on every store, local and remote; returns how many were
    /// deleted.
    pub(crate) async fn delete_under(&self, prefix: &str) -> anyhow::Result<usize> {
        let prefix = Path::from(prefix);
        let mut deleted = 0;
        let ids = self
            .storages
            .local_ids()
            .iter()
            .map(String::as_str)
            .chain(self.storages.remote_id());
        for id in ids {
            let store = self
                .storages
                .get(id)
                .ok_or_else(|| anyhow::anyhow!("unknown store {id}"))?;
            let found: Vec<Path> = store
                .list(Some(&prefix))
                .map_ok(|meta| meta.location)
                .try_collect()
                .await?;
            for path in found {
                match store.delete(&path).await {
                    Ok(()) => deleted += 1,
                    Err(object_store::Error::NotFound { .. }) => {}
                    Err(err) => return Err(err.into()),
                }
            }
        }
        Ok(deleted)
    }

    /// Delete an object from its staging store ([`Self::placed`]).
    pub(crate) async fn delete(&self, storage_key: &str) -> anyhow::Result<()> {
        self.delete_from(storage_key, self.placed(storage_key))
            .await
    }

    /// Delete an object from the store `storage_id` (one not there is deleted).
    pub(crate) async fn delete_from(
        &self,
        storage_key: &str,
        storage_id: &str,
    ) -> anyhow::Result<()> {
        let store = self
            .storages
            .get(storage_id)
            .ok_or_else(|| anyhow::anyhow!("unknown store {storage_id}"))?;
        match store.delete(&Path::from(storage_key)).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(err) => Err(err.into()),
        }
    }
}
