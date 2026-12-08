//! Leases: a name held by one holder at a time for a limited life. Where they are kept, as an
//! interface.

use std::time::Duration;

use async_trait::async_trait;

use super::BusError;

/// Where the leases and the names ever offered are kept.
#[async_trait]
pub trait LeaseStore: Send + Sync + 'static {
    /// Take `name` for `holder` for `life` unless someone holds it; false: held.
    async fn take(&self, name: &str, holder: &str, life: Duration) -> Result<bool, BusError>;

    /// Start `holder`'s life of `name` again; false: it is not `holder`'s (any more).
    async fn renew(&self, name: &str, holder: &str, life: Duration) -> Result<bool, BusError>;

    /// Give `holder`'s `name` back at once; nothing if it is not theirs.
    async fn give_back(&self, name: &str, holder: &str) -> Result<(), BusError>;

    /// The recorded names that start with `prefix`, in no order.
    async fn taken(&self, prefix: &str) -> Result<Vec<String>, BusError>;
}
