//! Counts by minute: per name, how many times something happened in each unix minute, kept for a
//! number of minutes. Where they are kept, as an interface.

use async_trait::async_trait;

use super::BusError;

/// Where the counts by minute are kept, each name's apart.
#[async_trait]
pub trait MinuteCountStore: Send + Sync + 'static {
    /// Every (minute, count) held for `name`.
    async fn read(&self, name: &str) -> Result<Vec<(u64, u64)>, BusError>;

    /// Set the counts of `cells` (minute, count) for `name`, drop its minutes that are
    /// `keep_minutes` or more before `now_minute`, and keep what is held for `keep_minutes` after
    /// this write.
    async fn write(
        &self,
        name: &str,
        cells: &[(u64, u64)],
        now_minute: u64,
        keep_minutes: u64,
    ) -> Result<(), BusError>;
}
