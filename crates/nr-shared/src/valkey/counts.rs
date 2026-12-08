//! [`MinuteCountStore`] on Valkey: each name a hash of its minutes' counts, written by its script.

use std::sync::LazyLock;

use async_trait::async_trait;
use redis::Script;
use serde_json::json;

use super::conn::Kv;
use super::keys;
use super::lua;
use crate::stores::{BusError, MinuteCountStore};

const MINUTE_MS: u64 = 60_000;

static WRITE: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/minute_counts_write.lua")]));

/// The counts by minute in Valkey.
#[derive(Debug)]
pub struct ValkeyMinuteCountStore {
    kv: Kv,
}

impl ValkeyMinuteCountStore {
    /// The counts by minute on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

#[async_trait]
impl MinuteCountStore for ValkeyMinuteCountStore {
    async fn read(&self, name: &str) -> Result<Vec<(u64, u64)>, BusError> {
        Ok(redis::cmd("HGETALL")
            .arg(keys::minute_counts(name))
            .query_async(&mut self.kv.conn())
            .await?)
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
        let cfg = json!({
            "cells": cells
                .iter()
                .map(|(minute, count)| [minute.to_string(), count.to_string()])
                .collect::<Vec<_>>(),
            "oldest": (now_minute + 1).saturating_sub(keep_minutes).to_string(),
            "keep_ms": (keep_minutes * MINUTE_MS).to_string(),
        });
        let _: i64 = lua::call(&WRITE, &[keys::minute_counts(name)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/live/valkey/counts.rs"]
mod live;
