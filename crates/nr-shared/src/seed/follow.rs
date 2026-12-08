//! Seed data held in memory and kept current by heard changes ([`follow()`], built on
//! [`crate::held::follow`]).

use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::{Docs, NamedSet, SeedKind, SeedStore, Stored};
use crate::held::{self, Follow};
use crate::stores::BusError;

/// `K`'s sets as `stored`, in their order, checked and compiled.
///
/// # Errors
/// Why the sets do not check.
pub fn take<K: SeedKind>(stored: &Stored) -> Result<K::Held, String> {
    let mut sets = Vec::with_capacity(stored.order.len());
    for name in &stored.order {
        let Some(json) = stored.sets.get(name) else {
            return Err(format!("{name}: the set is not stored"));
        };
        let files: Docs = serde_json::from_str(json)
            .map_err(|e| format!("{name}: not a set's documents as stored: {e}"))?;
        if let Some(other) = files.keys().find(|d| !K::DOCUMENTS.contains(&d.as_str())) {
            return Err(format!(
                "{name}/{other}: a {} set holds no such document; it may hold: {}",
                K::NAME,
                K::DOCUMENTS.join(", ")
            ));
        }
        sets.push(NamedSet {
            name: name.clone(),
            files,
        });
    }
    K::compile(K::merge(&sets)?)
}

/// `K`'s sets now, checked and compiled ([`take`]), with their stamp.
///
/// # Errors
/// [`LoadError`] when the store cannot be read, holds no set of the kind, or its sets do not check
/// (`take`).
pub(super) async fn load<K: SeedKind>(
    store: &impl SeedStore,
) -> Result<(K::Held, Option<String>), LoadError> {
    let stored = store.read(K::NAME).await.map_err(|err| LoadError {
        what: format!("the {} seed sets could not be read", K::NAME),
        source: Some(err),
    })?;
    if stored.version.is_none() {
        return Err(LoadError {
            what: format!(
                "no {kind} seed set in the store: the worker loads the sets \
                 worker.seeds.{kind} names when it starts",
                kind = K::NAME,
            ),
            source: None,
        });
    }
    let held = take::<K>(&stored).map_err(|why| LoadError {
        what: format!("the {} seed sets do not check: {why}", K::NAME),
        source: None,
    })?;
    Ok((held, stored.version))
}

/// Why a kind's sets were not loaded ([`super::Held::load`]).
#[derive(Debug, thiserror::Error)]
#[error("{what}")]
pub struct LoadError {
    what: String,
    #[source]
    source: Option<BusError>,
}

/// What takes seed data in a process.
#[async_trait]
pub trait Take: Send + 'static {
    /// Whether it takes the changes of `kind`.
    fn takes(&self, kind: &str) -> bool;

    /// Take what is stored now.
    async fn take(&mut self);
}

/// Follow `store` until `shutdown`.
pub async fn follow(
    store: &dyn SeedStore,
    takers: Vec<Box<dyn Take>>,
    shutdown: CancellationToken,
) {
    let token = shutdown.clone();
    let takers = Takers(Arc::new(Mutex::new(takers)));
    held::follow(takers, move |hear| store.follow(token, hear), shutdown).await;
}

/// The takers of a process, one change taken at a time.
#[derive(Clone)]
struct Takers(Arc<Mutex<Vec<Box<dyn Take>>>>);

impl Takers {
    /// Each taker of `kind` takes, in order (of every kind: `None`).
    async fn take(&self, kind: Option<&str>) {
        for taker in self.0.lock().await.iter_mut() {
            if kind.is_none_or(|k| taker.takes(k)) {
                taker.take().await;
            }
        }
    }
}

impl Follow for Takers {
    type Change = String;

    async fn read(&self) -> Result<(), BusError> {
        self.take(None).await;
        Ok(())
    }

    fn apply(&self, kind: String) {
        let takers = self.clone();
        tokio::spawn(async move { takers.take(Some(&kind)).await });
    }
}
