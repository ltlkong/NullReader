//! The worker's confirmations that what was put is stored.

use serde::{Deserialize, Serialize};

/// The worker's confirmation that an object is stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredBlob {
    /// The key it is stored under.
    pub storage_key: String,
    /// Its size in bytes.
    pub size: u64,
}

/// The worker's confirmation that a session bundle is stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredBundle {
    /// The key it is stored under.
    pub storage_key: String,
    /// When the worker deletes it (unix ms).
    pub expires_at_ms: u64,
}
