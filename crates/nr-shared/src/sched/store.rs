//! Where the timetables are kept, as an interface, and the typed calls on it.

use async_trait::async_trait;
use serde::{Serialize, de::DeserializeOwned};
use tokio_util::sync::CancellationToken;

use crate::bus::{BusError, Hear};

/// One timetable: entries as stored (their JSON), each with when it is due (unix ms).
#[async_trait]
pub trait TimetableStore: Send + Sync + 'static {
    /// Add `entry` at `due_at_ms`; an entry there already moves to it.
    async fn add(&self, entry: &str, due_at_ms: u64) -> Result<(), BusError>;

    /// Add `entry` at `due_at_ms` unless it is there (at whatever time).
    async fn add_missing(&self, entry: &str, due_at_ms: u64) -> Result<bool, BusError>;

    /// Take `entry` out, if it is there.
    async fn take_out(&self, entry: &str) -> Result<(), BusError>;

    /// When the earliest entry is due, if any.
    async fn earliest(&self) -> Result<Option<u64>, BusError>;

    /// Take out and return up to `limit` entries due at `now_ms`, earliest first, in one atomic
    /// step.
    async fn take_due(&self, now_ms: u64, limit: usize) -> Result<Vec<String>, BusError>;

    /// Tell `hear` the due time (unix ms) of each entry added that became the earliest, until
    /// `shutdown`.
    fn follow(&self, shutdown: CancellationToken, hear: Hear<u64>);
}

impl dyn TimetableStore {
    /// Schedule `item` for `due_at_ms`.
    ///
    /// # Errors
    /// [`BusError::Encode`] when `item` cannot be written as JSON.
    pub async fn schedule<T: Serialize>(&self, item: &T, due_at_ms: u64) -> Result<(), BusError> {
        self.add(&serde_json::to_string(item)?, due_at_ms).await
    }

    /// Schedule `item` for `due_at_ms` unless it is already scheduled (at whatever time).
    ///
    /// # Errors
    /// [`BusError::Encode`] when `item` cannot be written as JSON.
    pub async fn schedule_missing<T: Serialize>(
        &self,
        item: &T,
        due_at_ms: u64,
    ) -> Result<bool, BusError> {
        self.add_missing(&serde_json::to_string(item)?, due_at_ms)
            .await
    }

    /// Take `item` out of the timetable, if it is there.
    ///
    /// # Errors
    /// [`BusError::Encode`] when `item` cannot be written as JSON.
    pub async fn remove<T: Serialize>(&self, item: &T) -> Result<(), BusError> {
        self.take_out(&serde_json::to_string(item)?).await
    }

    /// Take out and return up to `limit` items due at `now_ms`.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the step.
    pub async fn pop_due<T: DeserializeOwned>(
        &self,
        now_ms: u64,
        limit: usize,
    ) -> Result<Vec<T>, BusError> {
        self.take_due(now_ms, limit)
            .await?
            .iter()
            .map(|entry| {
                serde_json::from_str(entry).map_err(|err| BusError::Decode {
                    key: entry.clone(),
                    what: "not an entry of this timetable".into(),
                    source: Some(err.into()),
                })
            })
            .collect()
    }
}
