//! Where the heads and the markers of stored bodies are kept, as an interface.

use std::time::Duration;

use async_trait::async_trait;

use super::{Head, Kept};
use crate::stores::BusError;

/// Where the heads and the markers of stored bodies are kept.
#[async_trait]
pub trait ResourceHeadStore: Send + Sync + 'static {
    /// The entry's head, or none (for one not of its shape too).
    async fn head(&self, entry_key: &str) -> Result<Option<Head>, BusError>;

    /// The storage key of the body of `digest`, when it was stored less than
    /// [`BODY_PUT_AGAIN_AFTER_MS`] ago (its marker).
    async fn body_put(&self, digest: &str) -> Result<Option<String>, BusError>;

    /// Write the entry's head, `kept` brought by `context`, in one step with what is stored.
    async fn keep(
        &self,
        entry_key: &str,
        kept: &Kept,
        context: &str,
        most: usize,
        ttl: Duration,
        body_put: bool,
    ) -> Result<(), BusError>;

    /// Forget the marker of `digest`: its body was not found as stored, and the next keep stores it
    /// again.
    async fn forget_body(&self, digest: &str) -> Result<(), BusError>;
}
