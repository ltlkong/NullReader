//! [`RegistryStore`] on Valkey.

use std::time::Duration;

use async_trait::async_trait;
use redis::AsyncCommands;
use tokio_util::sync::CancellationToken;

use super::conn::Kv;
use super::keys;
use super::signals;
use crate::registry::{Loaded, Registration, RegistryStore, Said};
use crate::stores::{BusError, Hear};

/// The registrations in Valkey.
#[derive(Debug, Clone)]
pub struct ValkeyRegistryStore {
    kv: Kv,
}

impl ValkeyRegistryStore {
    /// The registrations on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

fn wire(said: &Said) -> String {
    serde_json::to_string(said).expect("serializes")
}

#[async_trait]
impl RegistryStore for ValkeyRegistryStore {
    async fn beat(
        &self,
        registration: &Registration,
        life: Duration,
        said: &Said,
    ) -> Result<(), BusError> {
        let key = keys::registration(&registration.key());
        let _: () = redis::pipe()
            .set_ex(&key, serde_json::to_string(registration)?, life.as_secs())
            .ignore()
            .sadd(keys::REGISTRY_INDEX, &key)
            .ignore()
            .publish(keys::CH_REGISTRY, wire(said))
            .ignore()
            .query_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    async fn withdraw(&self, key: &str) -> Result<(), BusError> {
        let stored = keys::registration(key);
        let _: () = redis::pipe()
            .del(&stored)
            .ignore()
            .srem(keys::REGISTRY_INDEX, &stored)
            .ignore()
            .publish(
                keys::CH_REGISTRY,
                wire(&Said::Down {
                    key: key.to_string(),
                }),
            )
            .ignore()
            .query_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    /// In one round trip after the index is read.
    async fn load(&self) -> Result<Vec<(String, Loaded)>, BusError> {
        let mut conn = self.kv.conn();
        let registered: Vec<String> = conn.smembers(keys::REGISTRY_INDEX).await?;
        if registered.is_empty() {
            return Ok(Vec::new());
        }
        let mut pipe = redis::pipe();
        for key in &registered {
            pipe.get(key).pttl(key);
        }
        let read: Vec<redis::Value> = pipe.query_async(&mut conn).await?;
        let mut loaded = Vec::new();
        let mut dead = Vec::new();
        for (stored, pair) in registered.into_iter().zip(read.chunks(2)) {
            match decode(&stored, pair)? {
                Some(entry) => match stored.strip_prefix(keys::REGISTRY_PREFIX) {
                    Some(key) => loaded.push((key.to_string(), entry)),
                    None => dead.push(stored),
                },
                // An indexed key without a value expired: its instance died without withdrawing.
                None => dead.push(stored),
            }
        }
        if !dead.is_empty() {
            let _: redis::RedisResult<()> = conn.srem(keys::REGISTRY_INDEX, dead).await;
        }
        Ok(loaded)
    }

    async fn load_one(&self, key: &str) -> Result<Option<Loaded>, BusError> {
        let stored = keys::registration(key);
        let read: Vec<redis::Value> = redis::pipe()
            .get(&stored)
            .pttl(&stored)
            .query_async(&mut self.kv.conn())
            .await?;
        decode(&stored, &read)
    }

    fn follow(&self, shutdown: CancellationToken, hear: Hear<Said>) {
        signals::hear(&self.kv, keys::CH_REGISTRY, shutdown, said, hear);
    }
}

/// What an instance said, as published.
fn said(raw: &str) -> Result<Vec<Said>, String> {
    serde_json::from_str::<Said>(raw)
        .map(|said| vec![said])
        .map_err(|err| err.to_string())
}

/// A GET and a PTTL of registration `key`.
fn decode(key: &str, pair: &[redis::Value]) -> Result<Option<Loaded>, BusError> {
    let unread =
        |what: String, source: Option<Box<dyn std::error::Error + Send + Sync>>| BusError::Decode {
            key: key.to_string(),
            what,
            source,
        };
    let [value, ttl] = pair else {
        return Err(unread(format!("{} values read, not 2", pair.len()), None));
    };
    if *value == redis::Value::Nil {
        return Ok(None);
    }
    let raw: String = redis::from_redis_value(value.clone())
        .map_err(|e| unread("its value is no text".into(), Some(e.into())))?;
    let ttl: i64 = redis::from_redis_value(ttl.clone())
        .map_err(|e| unread("its time left is no number".into(), Some(e.into())))?;
    let registration = serde_json::from_str(&raw)
        .map_err(|e| unread("not a registration".into(), Some(e.into())))?;
    Ok(Some(Loaded {
        registration,
        left: Duration::from_millis(ttl.max(0) as u64),
    }))
}

#[cfg(test)]
#[path = "../../tests/live/valkey/registry.rs"]
mod live;

#[cfg(test)]
#[path = "../../tests/unit/valkey/registry.rs"]
mod tests;
