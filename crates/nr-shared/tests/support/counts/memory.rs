//! Counts by hour in process memory ([`nr_shared::counts`]), as the Valkey ones are written.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use async_trait::async_trait;

use nr_shared::bus::BusError;
use nr_shared::counts::HourCountStore;

/// The counts by hour in memory.
#[derive(Debug, Default)]
pub struct MemoryHourCountStore {
    /// Each name's counts, by hour.
    names: Mutex<HashMap<String, BTreeMap<u64, u64>>>,
}

#[async_trait]
impl HourCountStore for MemoryHourCountStore {
    async fn read(&self, name: &str) -> Result<Vec<(u64, u64)>, BusError> {
        Ok(self
            .names
            .lock()
            .unwrap()
            .get(name)
            .map_or_default(|hours| hours.iter().map(|(hour, count)| (*hour, *count)).collect()))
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
        let mut names = self.names.lock().unwrap();
        let hours = names.entry(name.to_string()).or_default();
        hours.extend(cells.iter().copied());
        hours.retain(|hour, _| hour + keep_hours > now_hour);
        Ok(())
    }
}
