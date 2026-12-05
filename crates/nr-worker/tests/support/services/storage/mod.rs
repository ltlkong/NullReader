//! The storage service on `object_store`'s in-memory stores, and a store that refuses every write.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use futures::StreamExt;
use futures::stream::BoxStream;
use nr_shared::model::FormatSpec;
use nr_shared::storage_key;
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::{
    CopyOptions, GetOptions, GetResult, ListResult, MultipartUpload, ObjectMeta, ObjectStore,
    ObjectStoreExt, PutMultipartOptions, PutOptions, PutPayload, PutResult,
};
use uuid::Uuid;

use super::{StorageService, StorageSet};

pub(crate) const REMOTE: &str = "remote";

pub(crate) fn memory() -> Arc<dyn ObjectStore> {
    Arc::new(InMemory::new())
}

pub(crate) struct Fixture {
    pub(crate) storage: StorageService,
    pub(crate) locals: Vec<(String, Arc<dyn ObjectStore>)>,
    pub(crate) remote: Arc<dyn ObjectStore>,
}

pub(crate) fn fixture(local_ids: &[&str], with_remote: bool) -> Fixture {
    let locals: Vec<(String, Arc<dyn ObjectStore>)> = local_ids
        .iter()
        .map(|id| (id.to_string(), memory()))
        .collect();
    let remote = memory();
    let storages = StorageSet::from_opened(
        locals.clone(),
        with_remote.then(|| (REMOTE.to_string(), remote.clone())),
    )
    .unwrap();
    Fixture {
        storage: StorageService::new(storages),
        locals,
        remote,
    }
}

impl Fixture {
    pub(crate) fn local(&self, id: &str) -> &Arc<dyn ObjectStore> {
        &self.locals.iter().find(|(i, _)| i == id).unwrap().1
    }

    pub(crate) async fn put(&self, key: &str, body: &'static str) -> String {
        let chunks = futures::stream::iter([Ok::<_, std::io::Error>(Bytes::from(body))]);
        let size = self.storage.put(key, "text/plain", chunks).await.unwrap();
        assert_eq!(size, body.len() as u64);
        self.storage.placed(key).to_string()
    }
}

/// A store that refuses every write.
#[derive(Debug)]
pub(crate) struct Refusing;

impl fmt::Display for Refusing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("refusing")
    }
}

fn refused() -> object_store::Error {
    object_store::Error::Generic {
        store: "refusing",
        source: "refused".into(),
    }
}

#[async_trait]
impl ObjectStore for Refusing {
    async fn put_opts(
        &self,
        _: &Path,
        _: PutPayload,
        _: PutOptions,
    ) -> object_store::Result<PutResult> {
        Err(refused())
    }

    async fn put_multipart_opts(
        &self,
        _: &Path,
        _: PutMultipartOptions,
    ) -> object_store::Result<Box<dyn MultipartUpload>> {
        Err(refused())
    }

    async fn get_opts(&self, _: &Path, _: GetOptions) -> object_store::Result<GetResult> {
        Err(refused())
    }

    fn delete_stream(
        &self,
        _: BoxStream<'static, object_store::Result<Path>>,
    ) -> BoxStream<'static, object_store::Result<Path>> {
        futures::stream::once(async { Err(refused()) }).boxed()
    }

    fn list(&self, _: Option<&Path>) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        futures::stream::once(async { Err(refused()) }).boxed()
    }

    async fn list_with_delimiter(&self, _: Option<&Path>) -> object_store::Result<ListResult> {
        Err(refused())
    }

    async fn copy_opts(&self, _: &Path, _: &Path, _: CopyOptions) -> object_store::Result<()> {
        Err(refused())
    }
}

pub(crate) async fn holds(store: &Arc<dyn ObjectStore>, key: &str) -> bool {
    store.head(&Path::from(key)).await.is_ok()
}

pub(crate) fn artifact(task: Uuid, step: u16) -> String {
    storage_key::artifact(
        task,
        step,
        &FormatSpec::new("text-a", "txt", "text/plain", true),
    )
}
