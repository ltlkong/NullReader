//! Stored resources shared across requests.

#[cfg(test)]
#[path = "../../tests/support/resources/memory.rs"]
mod memory;
mod store;

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::time::DAY_MS;

#[cfg(test)]
pub use memory::MemoryResourceHeadStore;
pub use store::ResourceHeadStore;

/// The longest a head is kept (ms), fresh or not.
pub const HEAD_KEPT_AT_MOST_MS: u64 = 7 * DAY_MS;

/// How long (ms) a body once stored is not stored again.
pub const BODY_PUT_AGAIN_AFTER_MS: u64 = 7 * DAY_MS;

/// The days a body is kept after the day it was stored.
pub const BODY_KEPT_DAYS: u64 = (BODY_PUT_AGAIN_AFTER_MS + HEAD_KEPT_AT_MOST_MS) / DAY_MS + 1;

/// The key an entry is stored under: the origin it was asked from and its address without the
/// fragment.
pub fn entry_key(origin: Option<&str>, url: &str) -> String {
    let url = url.split_once('#').map_or(url, |(url, _)| url);
    format!("{} {url}", origin.unwrap_or("-"))
}

/// How long a head asked to be kept `ttl` is kept.
pub fn head_kept_ms(ttl: Duration) -> u64 {
    (ttl.as_millis() as u64).clamp(1, HEAD_KEPT_AT_MOST_MS)
}

/// What is stored of an entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Head {
    /// How the response may be cached, as the scrapers' cache rules write it.
    pub policy: serde_json::Value,
    /// Whether it is the same file for every visitor.
    pub every_visitor_alike: bool,
    /// The SHA-256 of the decoded body, hex.
    pub digest: String,
    /// The body's storage key.
    pub body: String,
    /// The contexts that brought this very body, at most as many as the writers name.
    pub brought_by: Vec<String>,
}

/// What a context brought, as it keeps it: a [`Head`] but the contexts, which the store merges.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// How the response may be cached, as the head's `policy`.
    pub policy: serde_json::Value,
    /// Whether it is the same file for every visitor.
    pub every_visitor_alike: bool,
    /// The SHA-256 of the decoded body, hex.
    pub digest: String,
    /// The body's storage key.
    pub body: String,
}

#[cfg(test)]
#[path = "../../tests/unit/resources/mod.rs"]
mod tests;
