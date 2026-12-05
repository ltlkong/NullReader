//! [`LeaseStore`] on Valkey: each lease a string key holding its holder's token with an expiry.

use std::sync::LazyLock;
use std::time::Duration;

use async_trait::async_trait;
use redis::{AsyncCommands, Script};
use serde_json::json;

use super::conn::Kv;
use super::keys;
use super::lua;
use crate::bus::BusError;
use crate::lease::LeaseStore;

static TAKE: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/lease_take.lua")]));
static RENEW: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/lease_renew.lua")]));
static GIVE_BACK: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/lease_give_back.lua")]));

/// The leases in Valkey, each taken, renewed and given back by its script.
#[derive(Debug)]
pub struct ValkeyLeaseStore {
    kv: Kv,
}

impl ValkeyLeaseStore {
    /// The leases on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

#[async_trait]
impl LeaseStore for ValkeyLeaseStore {
    async fn take(&self, name: &str, holder: &str, life: Duration) -> Result<bool, BusError> {
        let cfg = json!({
            "holder": holder,
            "life_ms": (life.as_millis() as u64).to_string(),
            "name": name,
        });
        let taken: i64 = lua::call(&TAKE, &[keys::lease(name), keys::LEASES.to_string()], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(taken == 1)
    }

    async fn renew(&self, name: &str, holder: &str, life: Duration) -> Result<bool, BusError> {
        let cfg = json!({"holder": holder, "life_ms": (life.as_millis() as u64).to_string()});
        let renewed: i64 = lua::call(&RENEW, &[keys::lease(name)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(renewed == 1)
    }

    async fn give_back(&self, name: &str, holder: &str) -> Result<(), BusError> {
        let _: i64 = lua::call(&GIVE_BACK, &[keys::lease(name)], &json!({"holder": holder}))
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    async fn taken(&self, prefix: &str) -> Result<Vec<String>, BusError> {
        let names: Vec<String> = self.kv.conn().smembers(keys::LEASES).await?;
        Ok(names
            .into_iter()
            .filter(|n| n.starts_with(prefix))
            .collect())
    }
}

#[cfg(test)]
#[path = "../../tests/live/valkey/lease.rs"]
mod live;
