#![allow(
    clippy::unwrap_used,
    reason = "test support: a failed unwrap fails the test that called it"
)]

use std::sync::Arc;

use super::{Kv, Traffic};

impl Kv {
    /// The same connection, counting what goes over it from this handle (and its clones) on.
    pub fn counted(&self) -> (Self, Arc<Traffic>) {
        let traffic = Arc::new(Traffic::default());
        let kv = Self {
            conn: self.conn.clone(),
            signals: self.signals.clone(),
            traffic: Some(traffic.clone()),
        };
        (kv, traffic)
    }
}

/// What tests do to a Valkey of their own: clear it, read what the stack wrote.
impl Kv {
    /// Delete these keys.
    pub async fn clear_keys(&self, keys: &[&str]) {
        let _: () = redis::cmd("DEL")
            .arg(keys)
            .query_async(&mut self.conn())
            .await
            .unwrap();
    }

    /// Delete every key matching the pattern (`nr:*`).
    pub async fn clear_matching(&self, pattern: &str) {
        let stale: Vec<String> = redis::cmd("KEYS")
            .arg(pattern)
            .query_async(&mut self.conn())
            .await
            .unwrap();
        if !stale.is_empty() {
            let names: Vec<&str> = stale.iter().map(String::as_str).collect();
            self.clear_keys(&names).await;
        }
    }

    /// Delete everything in the database.
    pub async fn clear_all(&self) {
        let _: () = redis::cmd("FLUSHALL")
            .query_async(&mut self.conn())
            .await
            .unwrap();
    }

    /// A sorted set's members with their scores, lowest first.
    pub async fn sorted_set(&self, key: &str) -> Vec<(String, u64)> {
        redis::cmd("ZRANGE")
            .arg(key)
            .arg(0)
            .arg(-1)
            .arg("WITHSCORES")
            .query_async(&mut self.conn())
            .await
            .unwrap()
    }

    /// One member's score in a sorted set.
    pub async fn score(&self, key: &str, member: &str) -> u64 {
        redis::cmd("ZSCORE")
            .arg(key)
            .arg(member)
            .query_async(&mut self.conn())
            .await
            .unwrap()
    }
}
