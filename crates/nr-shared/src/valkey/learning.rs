//! [`LearningStore`] on Valkey.

use std::collections::HashMap;
use std::sync::LazyLock;

use async_trait::async_trait;
use redis::{Script, ScriptInvocation};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::conn::Kv;
use super::keys;
use super::lua;
use super::signals::{self, fields};
use crate::bus::{BusError, Hear};
use crate::learning::{self, Changed, Counted, KEPT_DAYS, LearningStore, Level, Of, VENDOR_FIELD};

pub(crate) static COUNT_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/learning_count.lua")]));

/// The count of `counted` as one call of [`COUNT_SCRIPT`].
pub(crate) fn count_call(counted: &Counted) -> ScriptInvocation<'static> {
    let levels = learning::levels(counted);
    let mut keys: Vec<String> = levels.iter().map(|(of, _)| keys::learning(of)).collect();
    if counted.vendor.is_some() {
        keys.push(keys::learning(&Of::VendorOf(counted.site.origin.clone())));
    }
    let counts: Vec<Vec<serde_json::Value>> = levels
        .iter()
        .map(|(_, rows)| {
            rows.iter()
                .flat_map(|(row, counts)| {
                    let row = row.stored();
                    counts.counted().map(move |(counter, by)| {
                        json!({
                            "row": row,
                            "counter": counter.as_str(),
                            "by": (by.round() as i64).to_string(),
                        })
                    })
                })
                .collect()
        })
        .collect();
    let cfg = json!({
        "kept_days": KEPT_DAYS,
        "vendor": counted.vendor.as_deref().unwrap_or(""),
        "levels": counts,
    });
    lua::call(&COUNT_SCRIPT, &keys, &cfg)
}

/// The learned rows in Valkey.
#[derive(Debug, Clone)]
pub struct ValkeyLearningStore {
    kv: Kv,
}

impl ValkeyLearningStore {
    /// The learned rows on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

#[async_trait]
impl LearningStore for ValkeyLearningStore {
    async fn read(&self, of: &[Of]) -> Result<Vec<Level>, BusError> {
        if of.is_empty() {
            return Ok(Vec::new());
        }
        let mut pipe = redis::pipe();
        for level in of {
            pipe.hgetall(keys::learning(level));
        }
        let raw: Vec<HashMap<String, String>> = pipe.query_async(&mut self.kv.conn()).await?;
        of.iter()
            .zip(raw)
            .map(|(level, raw)| {
                Level::read(raw).map_err(|what| BusError::Decode {
                    key: keys::learning(level),
                    what,
                    source: None,
                })
            })
            .collect()
    }

    fn follow(&self, shutdown: CancellationToken, hear: Hear<Changed>) {
        let read = |message: &str| message.split('\n').map(changed).collect();
        signals::hear(&self.kv, keys::CH_HELD_LEARNING, shutdown, read, hear);
    }
}

/// A line of what a count said on [`keys::CH_HELD_LEARNING`].
fn changed(line: &str) -> Result<Changed, String> {
    let undecoded = |what: &str| format!("{line:?}: {what}");
    let [hash, field, value] = fields(line)[..] else {
        return Err(undecoded("not `<hash>\t<field>\t<value>`"));
    };
    let Some(of) = keys::learning_of(hash) else {
        return Err(undecoded("its hash is no level of what is learned"));
    };
    // The vendor's field is only the origin's vendor's.
    if (field == VENDOR_FIELD) != matches!(of, Of::VendorOf(_)) {
        return Err(undecoded(
            "the vendor's field is only the origin's vendor's",
        ));
    }
    Ok(Changed {
        of,
        field: field.to_string(),
        value: value.to_string(),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/valkey/learning.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/live/valkey/learning.rs"]
mod live;
