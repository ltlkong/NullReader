//! A kind's sets listed (read only), and one whole set replaced by an upload.

use std::sync::Arc;

use nr_shared::api::Page;
use nr_shared::bus::BusError;
use nr_shared::held::{self, Follow, Held, Weigh};
use nr_shared::seed::{
    self, NamedSet, SeedStore, SetApplied, SetListed, SetUpload, SetsListed, UploadError,
    is_valid_name,
};
use tokio_util::sync::CancellationToken;

use nr_shared::http::ApiError;

/// Why a kind is not listed.
#[derive(Debug)]
pub(crate) enum ListError {
    /// No set of the kind is stored in an order.
    NotStored,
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
struct Sets(Vec<SetListed>);

impl Weigh for Sets {
    fn heap(&self) -> usize {
        self.0
            .iter()
            .map(|set| std::mem::size_of::<SetListed>() + set.name.heap() + set.files.heap())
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

    /// Hold the listings and hear of their changes until `shutdown` ([`held::follow`]).
    pub(crate) async fn follow(&self, shutdown: CancellationToken) {
        let store = self.store.clone();
        let token = shutdown.clone();
        held::follow(
            self.clone(),
            move |hear| store.follow(token, hear),
            shutdown,
        )
        .await;
    }

    /// The page of at most `size` of `kind`'s sets, as stored, in their order, after the set named
    /// `after`.
    pub(crate) async fn list(
        &self,
        kind: &str,
        after: Option<&str>,
        size: u32,
    ) -> Result<Page<SetListed>, ListError> {
        let sets = self
            .listed
            .get_or_read(&kind.to_string(), async {
                let stored = self.store.read(kind).await?;
                match SetsListed::of(&stored)? {
                    Some(listed) => Ok(Arc::new(Sets(listed.sets))),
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
        let rest = &sets.0[from..];
        let items = rest[..rest.len().min(size as usize)].to_vec();
        let next = items
            .last()
            .filter(|_| rest.len() > items.len())
            .map(|last| last.name.clone());
        Ok(Page { items, next })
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
        let set = NamedSet {
            name: name.to_string(),
            docs: upload.files,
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

/// The listings held, kept by the kinds written.
impl Follow for SeedService {
    type Change = String;

    async fn read(&self) -> Result<(), BusError> {
        self.listed.read_afresh();
        Ok(())
    }

    /// A kind written: what is held of it is of the one before.
    fn apply(&self, kind: String) {
        self.listed.forget(&kind);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/seeds/sets.rs"]
mod tests;
