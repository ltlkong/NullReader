//! Work pools: open work is put in shared storage, and any active consumer with capacity picks it.

#[cfg(test)]
#[path = "../../tests/support/pool/memory.rs"]
mod memory;
mod picker;

#[cfg(test)]
pub use memory::MemoryPoolStore;
pub use picker::{Claim, PickerConfig, pick};

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use crate::model::ScraperKind;
use crate::stores::{BusError, Hear};

/// Pool of tasks, picked by planners: a new task, and a task handed back.
pub const TASKS: &str = "tasks";

/// Pool of planned steps for one scraper kind, picked by scrapers of that kind.
pub fn steps(kind: &ScraperKind) -> String {
    format!("steps:{kind}")
}

/// Pool of the parses a winning step set for one parser type, picked by parsers of that type.
pub fn parses(parser: &str) -> String {
    format!("parses:{parser}")
}

/// The time to offer work at that must not take a picker's room from any other work in its pool.
pub fn behind(now_ms: u64) -> u64 {
    now_ms.saturating_add(BEHIND_MS)
}

/// Far past any real time, and still exact as a sorted-set score.
const BEHIND_MS: u64 = 100_000_000_000_000;

/// One piece of open work: its id and tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolItem {
    /// Unique within the pool.
    pub id: String,
    /// Whose item it is alone: only a picker that names its tag claims it.
    pub tag: Option<String>,
}

/// Where an item stands in its pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemState {
    /// Set and waiting to be claimed.
    Open,
    /// Claimed by a picker.
    Claimed,
    /// Not in the pool: completed, or never set.
    Absent,
}

/// An item claimed, with its work as the claim read it.
#[derive(Debug, Clone)]
pub struct Claimed<W> {
    /// The item's id in its pool.
    pub id: String,
    /// What the claim read of the item's work.
    pub work: Work<W>,
}

/// What a claim read of an item's work.
#[derive(Debug, Clone, PartialEq)]
pub enum Work<W> {
    /// The work to do.
    Read(W),
    /// Its owner is gone: there is nothing to do, and the picker takes the item out.
    Gone,
    /// What the claim read of it does not read (why).
    Unread(String),
}

impl<W> From<Option<W>> for Work<W> {
    /// The work, or its owner gone.
    fn from(work: Option<W>) -> Self {
        work.map_or(Work::Gone, Work::Read)
    }
}

/// What a picker's handler did with its item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handled {
    /// The handler's own write took the item out of its pool.
    Removed,
    /// The picker takes it out ([`PoolStore::complete`]).
    Done,
    /// Not done: the item stays claimed, for its owner's timetable entry to offer it again.
    Left,
}

/// An item a picker claimed, as its handler gets it.
#[derive(Debug, Clone)]
pub struct Picked<T> {
    /// The work to do, as the claim read it.
    pub work: T,
    /// When the picker claimed it (unix ms).
    pub claimed_at_ms: u64,
}

/// The storage of the work pools, beside the claims task management makes.
#[async_trait]
pub trait PoolStore: Send + Sync {
    /// The claimer is done with the item (whatever the result), or its work is no longer wanted.
    async fn complete(&self, pool: &str, id: &str) -> Result<(), BusError>;

    /// Where each of `ids` stands now.
    async fn states(&self, pool: &str, ids: &[String]) -> Result<Vec<ItemState>, BusError>;

    /// How many items wait open in the pool at their real time (not set [`behind`] the others).
    async fn waiting(&self, pool: &str) -> Result<u64, BusError>;

    /// Tell `hear` each time something is set in the pool (offered, or offered again), until
    /// `shutdown`.
    fn follow(&self, pool: &str, shutdown: CancellationToken, hear: Hear<()>);
}
