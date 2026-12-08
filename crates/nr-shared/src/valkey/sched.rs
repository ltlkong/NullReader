//! [`TimetableStore`] on Valkey.

use std::sync::LazyLock;

use async_trait::async_trait;
use redis::{AsyncCommands, Script};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::conn::Kv;
use super::keys;
use super::lua;
use super::signals;
use crate::sched::TimetableStore;
use crate::stores::{BusError, Hear};

static TAKE_DUE: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[lua::SCHED_ADD, include_str!("scripts/sched_take_due.lua")]));
static DONE: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/sched_done.lua")]));
static ADD: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[lua::SCHED_ADD, include_str!("scripts/sched_entry_add.lua")]));

/// One timetable in Valkey.
#[derive(Debug, Clone)]
pub struct ValkeyTimetableStore {
    kv: Kv,
    key: String,
    /// Where the due time of an entry added that is the earliest is published.
    added: String,
}

impl ValkeyTimetableStore {
    /// The timetable named `name`.
    pub fn new(kv: Kv, name: &str) -> Self {
        Self {
            kv,
            key: keys::timetable(name),
            added: keys::timetable_added(name),
        }
    }
}

impl ValkeyTimetableStore {
    async fn due_add(&self, entry: &str, due_at_ms: u64, missing: bool) -> Result<bool, BusError> {
        let cfg = json!({"at": due_at_ms.to_string(), "entry": entry, "missing": missing});
        let added: usize = lua::call(&ADD, std::slice::from_ref(&self.key), &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(added > 0)
    }
}

#[async_trait]
impl TimetableStore for ValkeyTimetableStore {
    async fn add(&self, entry: &str, due_at_ms: u64) -> Result<(), BusError> {
        self.due_add(entry, due_at_ms, false).await?;
        Ok(())
    }

    async fn add_missing(&self, entry: &str, due_at_ms: u64) -> Result<bool, BusError> {
        self.due_add(entry, due_at_ms, true).await
    }

    async fn take_out(&self, entry: &str) -> Result<(), BusError> {
        let _: usize = self.kv.conn().zrem(&self.key, entry).await?;
        Ok(())
    }

    async fn earliest(&self) -> Result<Option<u64>, BusError> {
        let first: Vec<(String, f64)> = self.kv.conn().zrange_withscores(&self.key, 0, 0).await?;
        Ok(first.first().map(|(_, at)| *at as u64))
    }

    async fn take_due(
        &self,
        now_ms: u64,
        limit: usize,
        held_until_ms: Option<u64>,
    ) -> Result<Vec<String>, BusError> {
        let cfg = json!({
            "now": now_ms.to_string(),
            "limit": limit,
            "held_until": held_until_ms.map_or_else(String::new, |at| at.to_string()),
        });
        Ok(lua::call(&TAKE_DUE, std::slice::from_ref(&self.key), &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?)
    }

    async fn done(&self, entry: &str, held_until_ms: u64) -> Result<(), BusError> {
        let cfg = json!({"entry": entry, "held_until": held_until_ms.to_string()});
        let _: i64 = lua::call(&DONE, std::slice::from_ref(&self.key), &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    fn follow(&self, shutdown: CancellationToken, hear: Hear<u64>) {
        signals::hear(
            &self.kv,
            &self.added,
            shutdown,
            |at| {
                at.parse()
                    .map(|at| vec![at])
                    .map_err(|_| format!("{at:?} is no time"))
            },
            hear,
        );
    }
}

#[cfg(test)]
#[path = "../../tests/live/valkey/sched.rs"]
mod live;
