//! [`ResourceHeadStore`] on Valkey (the keys: [`keys::resource_head`],
//! [`keys::resource_body_put`]).

use std::sync::LazyLock;
use std::time::Duration;

use async_trait::async_trait;
use redis::Script;
use serde::Deserialize;
use serde_json::json;

use super::conn::Kv;
use super::keys;
use super::lua;
use crate::bus::BusError;
use crate::resources::{BODY_PUT_AGAIN_AFTER_MS, Head, Kept, ResourceHeadStore, head_kept_ms};

static KEEP: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/resource_keep.lua")]));

/// The stored resources' heads and their bodies' markers in Valkey.
#[derive(Debug, Clone)]
pub struct ValkeyResourceHeadStore {
    kv: Kv,
}

impl ValkeyResourceHeadStore {
    /// The heads and markers on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

/// A head as `scripts/resource_keep.lua` stores it.
#[derive(Deserialize)]
struct Stored {
    kept: String,
    brought_by: Vec<String>,
}

/// The head stored as `raw`; one that does not read is the error, saying why.
fn head_of(key: &str, raw: &str) -> Result<Head, BusError> {
    let unread = |what: &str, err: serde_json::Error| BusError::Decode {
        key: key.to_string(),
        what: what.into(),
        source: Some(err.into()),
    };
    let stored: Stored = serde_json::from_str(raw).map_err(|err| unread("not a head", err))?;
    let kept: Kept = serde_json::from_str(&stored.kept)
        .map_err(|err| unread("what was brought: not as written", err))?;
    Ok(Head {
        policy: kept.policy,
        every_visitor_alike: kept.every_visitor_alike,
        digest: kept.digest,
        body: kept.body,
        brought_by: stored.brought_by,
    })
}

#[async_trait]
impl ResourceHeadStore for ValkeyResourceHeadStore {
    async fn head(&self, entry_key: &str) -> Result<Option<Head>, BusError> {
        let key = keys::resource_head(entry_key);
        let raw: Option<String> = redis::cmd("GET")
            .arg(&key)
            .query_async(&mut self.kv.conn())
            .await?;
        // A head that does not read fails the read, with its key.
        raw.map(|raw| head_of(&key, &raw)).transpose()
    }

    async fn body_put(&self, digest: &str) -> Result<Option<String>, BusError> {
        Ok(redis::cmd("GET")
            .arg(keys::resource_body_put(digest))
            .query_async(&mut self.kv.conn())
            .await?)
    }

    async fn keep(
        &self,
        entry_key: &str,
        kept: &Kept,
        context: &str,
        most: usize,
        ttl: Duration,
        body_put: bool,
    ) -> Result<(), BusError> {
        let keys = [
            keys::resource_head(entry_key),
            keys::resource_body_put(&kept.digest),
        ];
        let cfg = json!({
            "kept": serde_json::to_string(kept)?,
            "digest": kept.digest,
            "context": context,
            "most": most.max(1),
            "head_ms": head_kept_ms(ttl).to_string(),
            "body": if body_put { kept.body.as_str() } else { "" },
            "marker_ms": BODY_PUT_AGAIN_AFTER_MS.to_string(),
        });
        let _: i64 = lua::call(&KEEP, &keys, &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    async fn forget_body(&self, digest: &str) -> Result<(), BusError> {
        let _: i64 = redis::cmd("DEL")
            .arg(keys::resource_body_put(digest))
            .query_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/support/valkey/resources.rs"]
mod sample;
#[cfg(test)]
#[path = "../../tests/unit/valkey/resources.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/live/valkey/resources.rs"]
mod live;
