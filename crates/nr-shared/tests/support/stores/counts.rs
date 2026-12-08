//! Counts by minute in process memory ([`nr_shared::stores::MinuteCountStore`]), as the Valkey ones
//! are written.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use async_trait::async_trait;

use nr_shared::stores::{BusError, MinuteCountStore};

/// The counts by minute in memory.
#[derive(Debug, Default)]
pub struct MemoryMinuteCountStore {
    /// Each name's counts, by minute.
    names: Mutex<HashMap<String, BTreeMap<u64, u64>>>,
}

#[async_trait]
impl MinuteCountStore for MemoryMinuteCountStore {
    async fn read(&self, name: &str) -> Result<Vec<(u64, u64)>, BusError> {
        Ok(self
            .names
            .lock()
            .unwrap()
            .get(name)
            .map_or_default(|minutes| {
                minutes
                    .iter()
                    .map(|(minute, count)| (*minute, *count))
                    .collect()
            }))
    }

    async fn write(
        &self,
        name: &str,
        cells: &[(u64, u64)],
        now_minute: u64,
        keep_minutes: u64,
    ) -> Result<(), BusError> {
        if cells.is_empty() {
            return Ok(());
        }
        let mut names = self.names.lock().unwrap();
        let minutes = names.entry(name.to_string()).or_default();
        minutes.extend(cells.iter().copied());
        minutes.retain(|minute, _| minute + keep_minutes > now_minute);
        Ok(())
    }
}
