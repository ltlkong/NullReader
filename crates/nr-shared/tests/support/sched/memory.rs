use std::sync::Mutex;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use nr_shared::sched::TimetableStore;
use nr_shared::stores::{BusError, Hear, Heard};

/// A timetable in process memory with the same semantics as the Valkey one.
#[derive(Default)]
pub struct MemoryTimetableStore {
    /// Entries with their due times, the earliest first (then in the order added).
    entries: Mutex<Vec<(String, u64)>>,
    followers: Mutex<Vec<Hear<u64>>>,
}

impl std::fmt::Debug for MemoryTimetableStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryTimetableStore")
            .field("entries", &self.entries())
            .finish_non_exhaustive()
    }
}

impl MemoryTimetableStore {
    /// Every entry with its due time, the earliest first.
    pub fn entries(&self) -> Vec<(String, u64)> {
        self.entries.lock().unwrap().clone()
    }

    fn put(&self, entries: &mut Vec<(String, u64)>, entry: &str, due_at_ms: u64) {
        let earliest = entries.first().is_none_or(|(_, at)| due_at_ms < *at);
        let after = entries.partition_point(|(_, at)| *at <= due_at_ms);
        entries.insert(after, (entry.to_string(), due_at_ms));
        if earliest {
            for hear in self.followers.lock().unwrap().iter_mut() {
                hear(Heard::Change(due_at_ms));
            }
        }
    }
}

#[async_trait]
impl TimetableStore for MemoryTimetableStore {
    async fn add(&self, entry: &str, due_at_ms: u64) -> Result<(), BusError> {
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|(e, _)| e != entry);
        self.put(&mut entries, entry, due_at_ms);
        Ok(())
    }

    async fn add_missing(&self, entry: &str, due_at_ms: u64) -> Result<bool, BusError> {
        let mut entries = self.entries.lock().unwrap();
        if entries.iter().any(|(e, _)| e == entry) {
            return Ok(false);
        }
        self.put(&mut entries, entry, due_at_ms);
        Ok(true)
    }

    async fn take_out(&self, entry: &str) -> Result<(), BusError> {
        self.entries.lock().unwrap().retain(|(e, _)| e != entry);
        Ok(())
    }

    async fn earliest(&self) -> Result<Option<u64>, BusError> {
        Ok(self.entries.lock().unwrap().first().map(|(_, at)| *at))
    }

    async fn take_due(
        &self,
        now_ms: u64,
        limit: usize,
        held_until_ms: Option<u64>,
    ) -> Result<Vec<String>, BusError> {
        let mut entries = self.entries.lock().unwrap();
        let due = entries.partition_point(|(_, at)| *at <= now_ms).min(limit);
        let taken: Vec<String> = entries.drain(..due).map(|(e, _)| e).collect();
        // Held, each is due again then; an entry due now was the earliest, so no one is told.
        if let Some(until) = held_until_ms {
            for entry in &taken {
                let after = entries.partition_point(|(_, at)| *at <= until);
                entries.insert(after, (entry.clone(), until));
            }
        }
        Ok(taken)
    }

    async fn done(&self, entry: &str, held_until_ms: u64) -> Result<(), BusError> {
        self.entries
            .lock()
            .unwrap()
            .retain(|(e, at)| e != entry || *at != held_until_ms);
        Ok(())
    }

    fn follow(&self, _shutdown: CancellationToken, mut hear: Hear<u64>) {
        hear(Heard::Subscribed);
        self.followers.lock().unwrap().push(hear);
    }
}
