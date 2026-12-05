use std::collections::HashMap;
use std::sync::Arc;

use object_store::ObjectStore;
use object_store::aws::AmazonS3Builder;
use xxhash_rust::xxh3::xxh3_64;

use crate::config::StorageConfig;

/// The configured storages, addressable by id.
#[derive(Clone)]
pub(crate) struct StorageSet {
    by_id: Arc<HashMap<String, Arc<dyn ObjectStore>>>,
    local_ids: Arc<Vec<String>>,
    remote_id: Option<String>,
}

impl StorageSet {
    pub(crate) fn build(
        local: &[StorageConfig],
        remote: Option<&StorageConfig>,
    ) -> anyhow::Result<Self> {
        let connected = |cfg: &StorageConfig| anyhow::Ok((cfg.id.clone(), connect(cfg)?));
        Self::from_opened(
            local.iter().map(connected).collect::<Result<_, _>>()?,
            remote.map(connected).transpose()?,
        )
    }

    /// The set of already opened storages: the local ones in placement order, and the remote one if
    /// any.
    pub(crate) fn from_opened(
        local: Vec<(String, Arc<dyn ObjectStore>)>,
        remote: Option<(String, Arc<dyn ObjectStore>)>,
    ) -> anyhow::Result<Self> {
        let local_ids: Vec<String> = local.iter().map(|(id, _)| id.clone()).collect();
        let remote_id = remote.as_ref().map(|(id, _)| id.clone());
        let mut by_id = HashMap::new();
        for (id, store) in local.into_iter().chain(remote) {
            anyhow::ensure!(!by_id.contains_key(&id), "duplicate store id {id:?}");
            by_id.insert(id, store);
        }
        Ok(Self {
            by_id: Arc::new(by_id),
            local_ids: Arc::new(local_ids),
            remote_id,
        })
    }

    pub(crate) fn get(&self, id: &str) -> Option<Arc<dyn ObjectStore>> {
        self.by_id.get(id).cloned()
    }

    pub(crate) fn local_ids(&self) -> &[String] {
        &self.local_ids
    }

    pub(crate) fn remote_id(&self) -> Option<&str> {
        self.remote_id.as_deref()
    }

    /// Pick the local store for a new object.
    pub(crate) fn pick_local(&self, affinity: &[u8]) -> &str {
        let idx = xxh3_64(affinity) as usize % self.local_ids.len();
        &self.local_ids[idx]
    }
}

fn connect(cfg: &StorageConfig) -> anyhow::Result<Arc<dyn ObjectStore>> {
    let mut builder = AmazonS3Builder::new()
        .with_bucket_name(&cfg.bucket)
        .with_access_key_id(&cfg.access_key)
        .with_secret_access_key(&cfg.secret_key)
        .with_region(&cfg.region);
    if let Some(endpoint) = &cfg.endpoint {
        builder = builder
            .with_endpoint(endpoint)
            .with_allow_http(endpoint.starts_with("http://"))
            .with_virtual_hosted_style_request(false);
    }
    Ok(Arc::new(builder.build()?))
}
