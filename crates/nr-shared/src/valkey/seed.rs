//! Seed data in Valkey: the only code that issues Valkey commands for it.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use async_trait::async_trait;
use redis::Script;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::conn::Kv;
use super::keys;
use super::lua;
use super::signals;
use crate::bus::{BusError, Hear};
use crate::seed::{SeedStore, Stored, Swap};

static SWAP_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/seed_swap.lua")]));

/// Every kind of seed data in Valkey.
#[derive(Debug, Clone)]
pub struct ValkeySeedStore {
    kv: Kv,
}

impl ValkeySeedStore {
    /// Seed data on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

#[async_trait]
impl SeedStore for ValkeySeedStore {
    async fn read(&self, kind: &str) -> Result<Stored, BusError> {
        type Read = (Option<String>, Option<String>, BTreeMap<String, String>);
        let (version, order, sets): Read = redis::pipe()
            .atomic()
            .get(keys::seed_version(kind))
            .get(keys::seed_order(kind))
            .hgetall(keys::seed_sets(kind))
            .query_async(&mut self.kv.conn())
            .await?;
        let order = match order {
            Some(json) => serde_json::from_str(&json).map_err(|err| BusError::Decode {
                key: keys::seed_order(kind),
                what: "not the sets' order".into(),
                source: Some(err.into()),
            })?,
            None => Vec::new(),
        };
        Ok(Stored {
            version,
            order,
            sets,
        })
    }

    async fn names(&self, kind: &str) -> Result<(Option<String>, Vec<String>), BusError> {
        Ok(redis::pipe()
            .atomic()
            .get(keys::seed_version(kind))
            .hkeys(keys::seed_sets(kind))
            .query_async(&mut self.kv.conn())
            .await?)
    }

    async fn sets(
        &self,
        kind: &str,
        names: &[String],
    ) -> Result<(Option<String>, Vec<Option<String>>), BusError> {
        let mut pipe = redis::pipe();
        pipe.atomic().get(keys::seed_version(kind));
        if names.is_empty() {
            let (version,): (Option<String>,) = pipe.query_async(&mut self.kv.conn()).await?;
            return Ok((version, Vec::new()));
        }
        pipe.cmd("HMGET").arg(keys::seed_sets(kind)).arg(names);
        Ok(pipe.query_async(&mut self.kv.conn()).await?)
    }

    async fn swap(&self, kind: &str, swap: &Swap<'_>) -> Result<bool, BusError> {
        let order = match swap.order {
            Some(order) => serde_json::to_string(order)?,
            None => String::new(),
        };
        let keys = [
            keys::seed_version(kind),
            keys::seed_sets(kind),
            keys::seed_order(kind),
        ];
        let cfg = json!({
            "read_at": swap.read_at.unwrap_or(""),
            "version": swap.version,
            "said": format!("{kind}\t{}", swap.version),
            "order": order,
            "write": swap.write.iter().map(|(name, set)| [name, set]).collect::<Vec<_>>(),
            "drop": swap.drop,
        });
        Ok(lua::call(&SWAP_SCRIPT, &keys, &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?)
    }

    fn follow(&self, shutdown: CancellationToken, hear: Hear<String>) {
        signals::hear(
            &self.kv,
            keys::CH_SEED,
            shutdown,
            |message| {
                changed_kind(message)
                    .map(|kind| vec![kind.to_string()])
                    .ok_or_else(|| "not `<kind>\t<stamp>`".to_string())
            },
            hear,
        );
    }
}

/// The kind a message on the channel (`<kind>\t<stamp>`) is of.
fn changed_kind(message: &str) -> Option<&str> {
    message.split_once('\t').map(|(kind, _)| kind)
}

#[cfg(test)]
#[path = "../../tests/unit/valkey/seed.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/live/valkey/seed.rs"]
mod live;
