//! Where the work pools are kept, as an interface.

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::ItemState;
use crate::bus::{BusError, Hear};

/// The storage of the work pools, beside the claims task management makes.
#[async_trait]
pub trait PoolStore: Send + Sync {
    /// The claimer is done with the item (whatever the result), or its work is no longer wanted.
    async fn complete(&self, pool: &str, id: &str) -> Result<(), BusError>;

    /// Where each of `ids` stands now.
    async fn states(&self, pool: &str, ids: &[String]) -> Result<Vec<ItemState>, BusError>;

    /// How many items wait open in the pool at their real time (not set [`behind`](super::behind)
    /// the others).
    async fn waiting(&self, pool: &str) -> Result<u64, BusError>;

    /// Tell `hear` each time something is set in the pool (offered, or offered again), until
    /// `shutdown`.
    fn follow(&self, pool: &str, shutdown: CancellationToken, hear: Hear<()>);
}
