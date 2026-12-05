use serde::Deserialize;

/// `worker.stores`: where results are staged, and the remote storage they are synced to.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Storages {
    /// At least one.
    pub local: Vec<StorageConfig>,
    pub remote: Option<StorageConfig>,
}

/// One S3-compatible storage.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StorageConfig {
    pub id: String,
    /// Absent means real AWS S3.
    pub endpoint: Option<String>,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
    #[serde(default = "default_region")]
    pub region: String,
}

fn default_region() -> String {
    "us-east-1".into()
}
