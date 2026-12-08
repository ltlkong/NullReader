//! [`PoolStore`] on Valkey.

use std::sync::LazyLock;

use async_trait::async_trait;
use redis::{Script, ScriptInvocation};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::conn::Kv;
use super::keys;
use super::lua;
use super::signals;
use crate::pool::{ItemState, PoolStore};
use crate::stores::{BusError, Hear};

/// How many of the oldest open items a claim examines for the picker's tags, and then reads at a
/// time for untagged ones.
const PREFER_WINDOW: usize = 64;

static COMPLETE: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[lua::POOL_ITEMS, include_str!("scripts/pool_complete.lua")]));

/// Pools in Valkey.
#[derive(Debug, Clone)]
pub struct ValkeyPoolStore {
    kv: Kv,
}

impl ValkeyPoolStore {
    /// The pools on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

/// The keys of one pool its commands here read.
pub(crate) struct PoolKeys {
    pub open: String,
    pub claimed: String,
    pub set: String,
}

impl PoolKeys {
    pub(super) fn of(pool: &str) -> Self {
        let key = |part: &str| keys::pool(pool, part);
        Self {
            open: key("open"),
            claimed: key("claimed"),
            set: key("set"),
        }
    }
}

/// A claim of `script` ([`lua::POOL_ITEMS`], a definition of `read` and [`lua::POOL_CLAIM`]) of up
/// to `max` items of `pool` at `now_ms`, preferring `prefer`.
pub(crate) fn claim_call<'a>(
    script: &'a Script,
    pool: &str,
    prefer: &[String],
    max: usize,
    now_ms: u64,
) -> ScriptInvocation<'a> {
    let cfg = json!({
        "pool": pool,
        "max": max,
        "now": now_ms.to_string(),
        "window": PREFER_WINDOW,
        "prefer": prefer,
    });
    lua::call(script, &[], &cfg)
}

#[async_trait]
impl PoolStore for ValkeyPoolStore {
    async fn complete(&self, pool: &str, id: &str) -> Result<(), BusError> {
        let _: i64 = lua::call(&COMPLETE, &[], &json!({"pool": pool, "id": id}))
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    async fn states(&self, pool: &str, ids: &[String]) -> Result<Vec<ItemState>, BusError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let keys = PoolKeys::of(pool);
        let mut pipe = redis::pipe();
        for id in ids {
            pipe.zscore(&keys.claimed, id).zscore(&keys.open, id);
        }
        let scores: Vec<Option<f64>> = pipe.query_async(&mut self.kv.conn()).await?;
        Ok(scores
            .chunks(2)
            .map(|s| match s {
                [Some(_), _] => ItemState::Claimed,
                [None, Some(_)] => ItemState::Open,
                _ => ItemState::Absent,
            })
            .collect())
    }

    async fn waiting(&self, pool: &str) -> Result<u64, BusError> {
        let behind = format!("({}", crate::pool::behind(0));
        let open = PoolKeys::of(pool).open;
        Ok(redis::cmd("ZCOUNT")
            .arg(open)
            .arg("-inf")
            .arg(behind)
            .query_async(&mut self.kv.conn())
            .await?)
    }

    fn follow(&self, pool: &str, shutdown: CancellationToken, hear: Hear<()>) {
        signals::hear(
            &self.kv,
            &PoolKeys::of(pool).set,
            shutdown,
            |_| Ok(vec![()]),
            hear,
        );
    }
}

#[cfg(test)]
#[path = "../../tests/live/valkey/pool.rs"]
mod live;
