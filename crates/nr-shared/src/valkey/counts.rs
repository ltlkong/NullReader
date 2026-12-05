//! [`HourCountStore`] on Valkey.

use async_trait::async_trait;

use super::conn::Kv;
use super::keys;
use crate::bus::BusError;
use crate::counts::HourCountStore;

const HOUR_MS: u64 = 3_600_000;

/// The counts by hour in Valkey.
#[derive(Debug)]
pub struct ValkeyHourCountStore {
    kv: Kv,
}

impl ValkeyHourCountStore {
    /// The counts by hour on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

#[async_trait]
impl HourCountStore for ValkeyHourCountStore {
    async fn read(&self, name: &str) -> Result<Vec<(u64, u64)>, BusError> {
        Ok(redis::cmd("HGETALL")
            .arg(keys::hour_counts(name))
            .query_async(&mut self.kv.conn())
            .await?)
    }

    async fn write(
        &self,
        name: &str,
        cells: &[(u64, u64)],
        now_hour: u64,
        keep_hours: u64,
    ) -> Result<(), BusError> {
        if cells.is_empty() {
            return Ok(());
        }
        let key = keys::hour_counts(name);
        // The hours that just left what is kept.
        let old: Vec<u64> = (keep_hours..keep_hours + 24)
            .filter_map(|back| now_hour.checked_sub(back))
            .collect();
        let mut pipe = redis::pipe();
        pipe.hset_multiple(&key, cells).ignore();
        if !old.is_empty() {
            pipe.hdel(&key, old).ignore();
        }
        pipe.pexpire(&key, (keep_hours * HOUR_MS) as i64).ignore();
        let _: () = pipe.query_async(&mut self.kv.conn()).await?;
        Ok(())
    }
}
