//! The worker's blob route on a loopback port, for this crate's tests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use nr_shared::http::internal_client;
use nr_shared::storage::{StoredBlob, WorkerClient};

/// One stored object: its storage key and content.
pub(crate) type Object = (String, Vec<u8>);

/// The documents placed, and the objects stored so far, in arrival order.
#[derive(Debug, Clone, Default)]
pub(crate) struct Blobs {
    documents: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    stored: Arc<Mutex<Vec<Object>>>,
}

impl Blobs {
    /// Place `body` under `key`, as a scraper stores a document.
    pub(crate) fn place(&self, key: &str, body: &[u8]) {
        self.documents
            .lock()
            .unwrap()
            .insert(key.to_string(), body.to_vec());
    }

    /// Every object stored so far, in arrival order.
    pub(crate) fn stored(&self) -> Vec<Object> {
        self.stored.lock().unwrap().clone()
    }

    /// The content stored under a key ending in `suffix`.
    pub(crate) fn ending(&self, suffix: &str) -> Option<Vec<u8>> {
        self.stored()
            .into_iter()
            .find(|(key, _)| key.ends_with(suffix))
            .map(|(_, data)| data)
    }
}

/// Start the worker; it keeps a body only when it arrived whole.
pub(crate) async fn worker() -> (WorkerClient, Blobs) {
    async fn get_blob(
        State(blobs): State<Blobs>,
        Path(key): Path<String>,
    ) -> Result<Vec<u8>, StatusCode> {
        blobs
            .documents
            .lock()
            .unwrap()
            .get(&key)
            .cloned()
            .ok_or(StatusCode::NOT_FOUND)
    }
    async fn put_blob(
        State(blobs): State<Blobs>,
        Path(key): Path<String>,
        headers: axum::http::HeaderMap,
        body: Body,
    ) -> Result<axum::Json<StoredBlob>, StatusCode> {
        // As the real worker: an object is stored with its content type.
        if !headers.contains_key(axum::http::header::CONTENT_TYPE) {
            return Err(StatusCode::BAD_REQUEST);
        }
        let bytes = axum::body::to_bytes(body, usize::MAX)
            .await
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        blobs
            .stored
            .lock()
            .unwrap()
            .push((key.clone(), bytes.to_vec()));
        Ok(axum::Json(StoredBlob {
            storage_key: key,
            size: bytes.len() as u64,
        }))
    }
    let blobs = Blobs::default();
    let app = Router::new()
        .route("/internal/blobs/{*key}", get(get_blob).put(put_blob))
        .with_state(blobs.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (
        WorkerClient::new(internal_client().unwrap(), &format!("http://{addr}")),
        blobs,
    )
}
