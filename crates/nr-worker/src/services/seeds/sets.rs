//! A kind's sets listed (read only), and one whole set replaced by an upload.

use std::sync::Arc;

use async_trait::async_trait;
use nr_shared::api::Page;
use nr_shared::held::{Held, Weigh};
use nr_shared::seed::{
    self, NamedSet, SeedStore, SetApplied, SetUpload, Take, UploadError, fetched, is_valid_name,
};
use nr_shared::stores::BusError;

use nr_shared::http::ApiError;

/// Why a kind is not listed.
#[derive(Debug)]
pub(crate) enum ListError {
    /// No set of the kind is stored in an order.
    NotStored,
    /// The kind is fetched data, which a worker service downloads: no set of it is listed.
    Fetched,
    /// The cursor names no set of the kind.
    NoSuchAfter,
    Store(BusError),
}

impl From<BusError> for ListError {
    fn from(err: BusError) -> Self {
        Self::Store(err)
    }
}

/// A kind's sets as listed, held in memory.
struct Sets(Vec<NamedSet>);

impl Weigh for Sets {
    fn heap(&self) -> usize {
        self.0
            .iter()
            .map(|set| std::mem::size_of::<NamedSet>() + set.name.heap() + set.files.heap())
            .sum()
    }
}

/// The seed data the worker lists and uploads.
#[derive(Clone)]
pub(crate) struct SeedService {
    store: Arc<dyn SeedStore>,
    /// Each kind's sets as listed, in their order.
    listed: Arc<Held<String, Arc<Sets>>>,
}

impl SeedService {
    /// The seed data of `store`, its listings weighing `bytes` at most
    /// ([`crate::config::machine::seed_listings`]).
    pub(crate) fn new(store: Arc<dyn SeedStore>, bytes: u64) -> Self {
        Self {
            store,
            listed: Arc::new(Held::new(bytes)),
        }
    }

    /// The page of at most `size` of `kind`'s sets, as stored, in their order, after the set named
    /// `after`.
    pub(crate) async fn list(
        &self,
        kind: &str,
        after: Option<&str>,
        size: u32,
    ) -> Result<Page<NamedSet>, ListError> {
        if fetched::is_fetched(kind) {
            return Err(ListError::Fetched);
        }
        let sets = self
            .listed
            .get_or_read(&kind.to_string(), async {
                let stored = self.store.read(kind).await?;
                match seed::listed(&stored)? {
                    Some(listed) => Ok(Arc::new(Sets(listed))),
                    None => Err(ListError::NotStored),
                }
            })
            .await?;
        let from = match after {
            None => 0,
            Some(after) => {
                sets.0
                    .iter()
                    .position(|set| set.name == after)
                    .ok_or(ListError::NoSuchAfter)?
                    + 1
            }
        };
        // One more than the page holds tells whether a page follows.
        let read = sets.0[from..]
            .iter()
            .take(size as usize + 1)
            .cloned()
            .collect();
        Ok(Page::cut(read, size, |last| last.name.clone()))
    }

    /// Replace `kind`'s set `name` by `upload`.
    pub(crate) async fn replace(
        &self,
        kind: &str,
        name: &str,
        upload: SetUpload,
    ) -> Result<SetApplied, ApiError> {
        check_name("kind", kind)?;
        check_name("set", name)?;
        if fetched::is_fetched(kind) {
            return Err(fetched_kind(kind));
        }
        let set = NamedSet {
            name: name.to_string(),
            files: upload.files,
        };
        match seed::upload(&self.store, kind, set).await {
            Ok(version) => {
                tracing::info!(kind, set = name, %version, "seed set replaced by an upload");
                Ok(SetApplied {
                    kind: kind.to_string(),
                    set: name.to_string(),
                    version,
                })
            }
            Err(err @ UploadError::Unknown { .. }) => Err(ApiError::not_found(err.to_string())),
            Err(UploadError::Store(err)) => Err(err.into()),
        }
    }
}

/// A kind's name is interpolated into a Valkey key, so anything that could change that key is
/// refused.
pub(crate) fn check_name(what: &str, name: &str) -> Result<(), ApiError> {
    if is_valid_name(name) {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "invalid_seed_set_name",
            format!("a seed {what}'s name must be 1-64 of a-z, 0-9, '-', '_'"),
        ))
    }
}

/// The answer to a fetched kind named on the seed routes: its lists are downloaded by a worker
/// service (`worker.block_lists`, `worker.notice_lists`), never listed or uploaded as a set.
pub(crate) fn fetched_kind(kind: &str) -> ApiError {
    ApiError::bad_request(
        "fetched_seed_kind",
        format!(
            "{kind:?} is fetched data: the worker downloads its lists from the addresses its \
             configuration names; no set of it is listed or uploaded"
        ),
    )
}

/// The listings held, read afresh whenever a kind listed is written (one of the worker's seed
/// takers, [`nr_shared::seed::follow`]).
#[async_trait]
impl Take for SeedService {
    fn takes(&self, kind: &str) -> bool {
        !fetched::is_fetched(kind)
    }

    async fn take(&mut self) {
        self.listed.read_afresh();
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/seeds/sets.rs"]
mod tests;
