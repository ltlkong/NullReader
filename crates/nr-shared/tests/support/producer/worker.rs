//! A worker's storage API on a loopback port, keeping what producers store in memory.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::put;
use nr_shared::http::internal_client;
use nr_shared::storage::{StoredBlob, WorkerClient};

/// One stored object: its storage key and content.
pub type Object = (String, Vec<u8>);

/// Objects stored so far, in arrival order.
#[derive(Debug, Clone, Default)]
pub struct Stored(Arc<Mutex<Vec<Object>>>);

impl Stored {
    /// Every object stored so far, in arrival order.
    pub fn all(&self) -> Vec<Object> {
        self.0.lock().expect("stored lock").clone()
    }

    /// The content stored under a key ending in `suffix`.
    pub fn ending(&self, suffix: &str) -> Option<Vec<u8>> {
        self.all()
            .into_iter()
            .find(|(key, _)| key.ends_with(suffix))
            .map(|(_, data)| data)
    }
}

/// Start the worker; it keeps a body only when it arrived whole.
pub async fn worker() -> (WorkerClient, Stored) {
    async fn put_blob(
        State(stored): State<Stored>,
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
        stored
            .0
            .lock()
            .expect("stored lock")
            .push((key.clone(), bytes.to_vec()));
        Ok(axum::Json(StoredBlob {
            storage_key: key,
            size: bytes.len() as u64,
        }))
    }
    let stored = Stored::default();
    let app = Router::new()
        .route("/internal/blobs/{*key}", put(put_blob))
        .with_state(stored.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (
        WorkerClient::new(internal_client().unwrap(), &format!("http://{addr}")),
        stored,
    )
}
