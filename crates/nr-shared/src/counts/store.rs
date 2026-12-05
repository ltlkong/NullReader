//! Where the counts by hour are kept, as an interface.

use async_trait::async_trait;

use crate::bus::BusError;

/// Where the counts by hour are kept, each name's apart.
#[async_trait]
pub trait HourCountStore: Send + Sync + 'static {
    /// Every (hour, count) held for `name`.
    async fn read(&self, name: &str) -> Result<Vec<(u64, u64)>, BusError>;

    /// Set the counts of `cells` (hour, count) for `name`, drop its hours that are `keep_hours` or
    /// more before `now_hour`, and keep what is held for `keep_hours` after this write.
    async fn write(
        &self,
        name: &str,
        cells: &[(u64, u64)],
        now_hour: u64,
        keep_hours: u64,
    ) -> Result<(), BusError>;
}
