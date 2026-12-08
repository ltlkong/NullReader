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
use crate::learning::{
    self, Changed, Counted, Counts, KEPT_DAYS, LearningStore, Level, Of, Row, VENDOR_FIELD,
};
use crate::stores::{BusError, Hear};
use crate::time::{day_of, day_start_ms};

pub(crate) static COUNT_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/learning_count.lua")]));

/// The count of `counted` at `now_ms` (the writer's clock: the day it is filed in) as one call of
/// [`COUNT_SCRIPT`]. The script finds the site's vendor, where [`learning::at_vendor`]'s rows are
/// counted, as it counts: the one `counted` names, else the origin's as it stands.
pub(crate) fn count_call(counted: &Counted, now_ms: u64) -> ScriptInvocation<'static> {
    let levels = learning::levels(counted);
    let mut keys: Vec<String> = levels.iter().map(|(of, _)| keys::learning(of)).collect();
    keys.push(keys::learning(&Of::VendorOf(counted.site.origin.clone())));
    let counts: Vec<Vec<serde_json::Value>> = levels.iter().map(|(_, rows)| stored(rows)).collect();
    let day = day_of(now_ms);
    let cfg = json!({
        "kept_days": KEPT_DAYS,
        "day": day,
        "gone_in_ms": day_start_ms(day + KEPT_DAYS) - now_ms,
        "vendor": counted.vendor.as_deref().unwrap_or(""),
        "levels": counts,
        "at_vendor": stored(&learning::at_vendor(counted)),
    });
    lua::call(&COUNT_SCRIPT, &keys, &cfg)
}

/// What `rows` add, as the count script takes it: each row's counts, each its row, counter and by
/// how much.
fn stored(rows: &[&(Row, Counts)]) -> Vec<serde_json::Value> {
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
