//! What a held entry weighs, so holdings are bounded by bytes, not counts.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

/// The bytes a value owns beyond its own size.
pub trait Weigh {
    /// The bytes it owns beyond its own size.
    fn heap(&self) -> usize;
}

/// What the allocator adds to an allocation.
pub const ALLOCATION: usize = 16;

/// What the cache keeps for each entry besides its key and value, the allocator's share included.
pub const ENTRY: usize = 320;

/// What an entry of `key` and `value` weighs in a holding.
pub fn weight<K: Weigh, V: Weigh>(key: &K, value: &V) -> u32 {
    let bytes = ENTRY + size_of::<K>() + key.heap() + size_of::<V>() + value.heap();
    u32::try_from(bytes).unwrap_or(u32::MAX)
}

/// A cache of entries weighing `bytes` in all ([`weight`]); the least valuable go first to make
/// room.
pub fn cache<K, V>(bytes: u64) -> moka::sync::Cache<K, V>
where
    K: Weigh + std::hash::Hash + Eq + Send + Sync + 'static,
    V: Weigh + Clone + Send + Sync + 'static,
{
    moka::sync::Cache::builder()
        .max_capacity(bytes)
        .weigher(|key: &K, value: &V| weight(key, value))
        .build()
}

/// A cache of entries weighing `bytes` in all ([`weight`]), asked from async code.
pub fn future_cache<K, V>(bytes: u64) -> moka::future::Cache<K, V>
where
    K: Weigh + std::hash::Hash + Eq + Send + Sync + 'static,
    V: Weigh + Clone + Send + Sync + 'static,
{
    moka::future::Cache::builder()
        .max_capacity(bytes)
        .weigher(|key: &K, value: &V| weight(key, value))
        .build()
}

/// `bytes` allocated in one allocation (none for none).
fn allocated(bytes: usize) -> usize {
    if bytes == 0 { 0 } else { bytes + ALLOCATION }
}

macro_rules! owns_nothing {
    ($($t:ty),*) => {
        $(impl Weigh for $t {
            fn heap(&self) -> usize {
                0
            }
        })*
    };
}

owns_nothing!(
    (),
    bool,
    u8,
    u16,
    u32,
    u64,
    i64,
    f32,
    f64,
    usize,
    AtomicU64,
    Duration,
    tokio::time::Instant,
    &str
);

impl Weigh for String {
    fn heap(&self) -> usize {
        allocated(self.capacity())
    }
}

/// A seed group's key: its text.
/// A country owns nothing.
impl Weigh for crate::model::Country {
    fn heap(&self) -> usize {
        0
    }
}

impl Weigh for crate::model::GroupKey {
    fn heap(&self) -> usize {
        allocated(self.as_str().len())
    }
}

/// A body as read: its bytes, allocated once.
impl Weigh for bytes::Bytes {
    fn heap(&self) -> usize {
        allocated(self.len())
    }
}

impl<T: Weigh> Weigh for Option<T> {
    fn heap(&self) -> usize {
        self.as_ref().map_or(0, Weigh::heap)
    }
}

impl<A: Weigh, B: Weigh> Weigh for (A, B) {
    fn heap(&self) -> usize {
        self.0.heap() + self.1.heap()
    }
}

impl<T: Weigh> Weigh for Vec<T> {
    fn heap(&self) -> usize {
        allocated(self.capacity() * size_of::<T>()) + self.iter().map(Weigh::heap).sum::<usize>()
    }
}

/// The two counts and the value, allocated together.
impl<T: Weigh> Weigh for Arc<T> {
    fn heap(&self) -> usize {
        allocated(2 * size_of::<usize>() + size_of::<T>()) + (**self).heap()
    }
}

/// The table's slots and what the entries own.
impl<K: Weigh, V: Weigh, S> Weigh for HashMap<K, V, S> {
    fn heap(&self) -> usize {
        let slots = match self.capacity() {
            0 => 0,
            n if n < 8 => (n + 1).next_power_of_two(),
            n => (n * 8 / 7).next_power_of_two(),
        };
        let table = if slots == 0 {
            0
        } else {
            allocated(slots * (size_of::<(K, V)>() + 1) + 16)
        };
        table + self.iter().map(|(k, v)| k.heap() + v.heap()).sum::<usize>()
    }
}

/// Nodes of room for eleven entries, filled to about six as entries are added one by one, and what
/// the entries own.
impl<K: Weigh, V: Weigh> Weigh for BTreeMap<K, V> {
    fn heap(&self) -> usize {
        let nodes = self.len().div_ceil(6);
        nodes * allocated(11 * size_of::<(K, V)>() + 16)
            + self.iter().map(|(k, v)| k.heap() + v.heap()).sum::<usize>()
    }
}

impl<T: Weigh> Weigh for BTreeSet<T> {
    fn heap(&self) -> usize {
        let nodes = self.len().div_ceil(6);
        nodes * allocated(11 * size_of::<T>() + 16) + self.iter().map(Weigh::heap).sum::<usize>()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/held/weigh.rs"]
mod tests;
