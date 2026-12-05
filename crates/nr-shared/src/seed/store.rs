//! Where seed data is stored: one interface for every kind.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use crate::bus::{BusError, Hear};

/// Everything stored of a kind, read in one step.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stored {
    /// The kind's version stamp; none when nothing of the kind is stored.
    pub version: Option<String>,
    /// The kind's sets, in their order (the worker's configured ones,
    /// [`crate::seed::SeedSets::start`]).
    pub order: Vec<String>,
    /// Set name -> the set as stored (the JSON of its documents; a fetched kind's text).
    pub sets: BTreeMap<String, String>,
}

/// One write of a kind, in one atomic step ([`SeedStore::swap`]).
#[derive(Debug, Clone, Copy)]
pub struct Swap<'a> {
    /// The kind's stamp the writer read: the write is taken only while it is still the stamp.
    pub read_at: Option<&'a str>,
    /// The kind's sets, in their order; `None` leaves the order stored as it is.
    pub order: Option<&'a [String]>,
    /// Each set (name, set) to store in the place of the set of that name.
    pub write: &'a [(String, String)],
    /// The sets to remove.
    pub drop: &'a [String],
    /// The kind's new stamp.
    pub version: &'a str,
}

/// Where seed data is stored.
#[async_trait]
pub trait SeedStore: Send + Sync + 'static {
    /// Everything stored of `kind`, read in one step.
    async fn read(&self, kind: &str) -> Result<Stored, BusError>;

    /// `kind`'s version stamp and the names of the sets stored, read in one step.
    async fn names(&self, kind: &str) -> Result<(Option<String>, Vec<String>), BusError>;

    /// `kind`'s version stamp and each of the sets `names`, read in one step (`None`: no such set).
    async fn sets(
        &self,
        kind: &str,
        names: &[String],
    ) -> Result<(Option<String>, Vec<Option<String>>), BusError>;

    /// In one atomic step, and only when `kind`'s stamp is still `swap.read_at`.
    async fn swap(&self, kind: &str, swap: &Swap<'_>) -> Result<bool, BusError>;

    /// Tell `hear` each kind written (it has a new version stamp), by its name, in order, until
    /// `shutdown`.
    fn follow(&self, shutdown: CancellationToken, hear: Hear<String>);
}

/// A shared store is a store.
#[async_trait]
impl<S: SeedStore + ?Sized> SeedStore for Arc<S> {
    async fn read(&self, kind: &str) -> Result<Stored, BusError> {
        (**self).read(kind).await
    }

    async fn names(&self, kind: &str) -> Result<(Option<String>, Vec<String>), BusError> {
        (**self).names(kind).await
    }

    async fn sets(
        &self,
        kind: &str,
        names: &[String],
    ) -> Result<(Option<String>, Vec<Option<String>>), BusError> {
        (**self).sets(kind, names).await
    }

    async fn swap(&self, kind: &str, swap: &Swap<'_>) -> Result<bool, BusError> {
        (**self).swap(kind, swap).await
    }

    fn follow(&self, shutdown: CancellationToken, hear: Hear<String>) {
        (**self).follow(shutdown, hear);
    }
}
