//! The worker's storage in memory ([`MemoryFiles`]: objects by storage key, a key not stored
//! answered as the worker answers it, 404), for the tests of every parent's module and the
//! intake's.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use bytes::Bytes;
use nr_shared::api::client::ClientError;
use nr_shared::storage::StoredBlob;

use crate::services::parent::files::Files;

/// The worker's storage in memory.
#[derive(Debug, Default)]
pub(crate) struct MemoryFiles {
    objects: Mutex<HashMap<String, (String, Bytes)>>,
}

impl MemoryFiles {
    /// Stores `body` under `key`, as a producer would have.
    pub(crate) fn put(&self, key: &str, body: impl Into<Bytes>) {
        self.objects
            .lock()
            .unwrap()
            .insert(key.to_owned(), ("application/json".to_owned(), body.into()));
    }

    /// The object under `key`, with its content type, once stored.
    pub(crate) fn get(&self, key: &str) -> Option<(String, Bytes)> {
        self.objects.lock().unwrap().get(key).cloned()
    }
}

#[async_trait]
impl Files for MemoryFiles {
    async fn read(&self, key: &str) -> Result<Bytes, ClientError> {
        self.get(key).map(|(_, body)| body).ok_or(ClientError::Api {
            status: 404,
            code: "not_found".into(),
            message: "not found".into(),
        })
    }

    async fn present(&self, key: &str) -> Result<bool, ClientError> {
        Ok(self.get(key).is_some())
    }

    async fn write(
        &self,
        key: &str,
        content_type: &str,
        body: Bytes,
    ) -> Result<StoredBlob, ClientError> {
        let size = body.len() as u64;
        self.objects
            .lock()
            .unwrap()
            .insert(key.to_owned(), (content_type.to_owned(), body));
        Ok(StoredBlob {
            storage_key: key.to_owned(),
            size,
        })
    }
}
