//! Seed data as a process holds it, each a taker the one subscription hands the changes of its kind
//! to ([`super::follow()`]).

use async_trait::async_trait;

use super::fetched::{self, FetchedKind};
use super::{SeedKind, SeedStore, Take, take};
use crate::bus::BusError;

/// `K`'s sets, checked and compiled ([`take`]), handed to `put` whenever new ones are stored.
pub struct HeldSet<K: SeedKind, S> {
    kinds: [&'static str; 1],
    store: S,
    version: Option<String>,
    put: Box<dyn Fn(K::Held) + Send>,
}

impl<K: SeedKind, S> std::fmt::Debug for HeldSet<K, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldSet")
            .field("kinds", &self.kinds)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl<K: SeedKind, S: SeedStore> HeldSet<K, S> {
    /// Following the set in use, read at `version`, which `put` replaces.
    pub fn new(store: S, version: Option<String>, put: impl Fn(K::Held) + Send + 'static) -> Self {
        Self {
            kinds: [K::NAME],
            store,
            version,
            put: Box::new(put),
        }
    }

    /// The stamp of the set in use (or last refused).
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }
}

#[async_trait]
impl<K: SeedKind, S: SeedStore> Take for HeldSet<K, S> {
    fn kinds(&self) -> &[&'static str] {
        &self.kinds
    }

    async fn take(&mut self) {
        let kind = K::NAME;
        let stored = match self.store.read(kind).await {
            Ok(stored) if stored.version == self.version => return,
            Ok(stored) if stored.version.is_none() => {
                tracing::error!(
                    kind,
                    "seed set: none stored (the store lost it); the one in memory stays in use"
                );
                return;
            }
            Ok(stored) => stored,
            Err(err) => {
                tracing::error!(
                    kind,
                    error = %crate::error::chain(&err),
                    "seed set: the store was not read; the one in memory stays in use"
                );
                return;
            }
        };
        // Sets refused stay refused until they change again.
        let previous = std::mem::replace(&mut self.version, stored.version.clone());
        match take::<K>(&stored) {
            Ok(held) => {
                tracing::info!(kind, version = ?self.version, "seed set changed");
                (self.put)(held);
            }
            Err(err) => tracing::error!(
                kind,
                error = %err,
                ?previous,
                "seed set changed but does not check: not taken; the one in memory stays in use"
            ),
        }
    }
}

/// The holder of a fetched kind `K`.
pub struct HeldFetched<K: FetchedKind, S> {
    kinds: [&'static str; 1],
    store: S,
    /// The stamp of the texts held.
    taken: Option<String>,
    put: Box<dyn Fn(K) + Send + Sync>,
}

impl<K: FetchedKind, S> std::fmt::Debug for HeldFetched<K, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldFetched")
            .field("kind", &K::NAME)
            .field("taken", &self.taken)
            .finish_non_exhaustive()
    }
}

impl<K: FetchedKind, S: SeedStore> HeldFetched<K, S> {
    /// `K`'s texts as `store` holds them now, handed to `put`, and followed from then on once given
    /// to [`super::follow()`].
    pub async fn start(store: S, put: impl Fn(K) + Send + Sync + 'static) -> Self {
        let mut holder = Self {
            kinds: [K::NAME],
            store,
            taken: None,
            put: Box::new(put),
        };
        holder.take_now().await;
        holder
    }

    /// The stamp of the texts held.
    pub fn taken(&self) -> Option<&str> {
        self.taken.as_deref()
    }

    /// The kind's texts read and, unless their stamp is held already, compiled and handed over.
    async fn take_now(&mut self) {
        let kind = K::NAME;
        let (version, texts) = match self.read().await {
            Ok(Some(read)) => read,
            Ok(None) => return,
            Err(err) => {
                tracing::error!(
                    kind,
                    error = %crate::error::chain(&err),
                    "fetched lists: cannot read them from the store; those in use stay until the next change heard"
                );
                return;
            }
        };
        if texts.is_empty() {
            tracing::error!(
                kind,
                "fetched lists: none in the store: NONE IS IN USE until the worker downloads the lists its configuration names"
            );
        }
        let bytes: usize = texts.iter().map(|(_, text)| text.len()).sum();
        let held = texts.len();
        let started = std::time::Instant::now();
        let compiled = match tokio::task::spawn_blocking(move || K::compile(&texts)).await {
            Ok(compiled) => compiled,
            Err(err) => {
                tracing::error!(
                    kind,
                    error = %crate::error::chain(&err),
                    "fetched lists: their compile did not finish; nothing new is taken"
                );
                return;
            }
        };
        for refused in compiled.refused() {
            tracing::error!(
                kind,
                list = %refused.list,
                why = %refused.why,
                "fetched list: does not compile: THIS LIST {} until a copy of it that compiles comes",
                K::REFUSED_DOES
            );
        }
        tracing::info!(
            kind,
            lists = compiled.compiled().len(),
            held,
            bytes,
            took_ms = started.elapsed().as_millis() as u64,
            version = ?version,
            "fetched lists compiled"
        );
        (self.put)(compiled);
        self.taken = version;
    }

    /// The stamp and the texts stored, by name; `None` when the stamp is the one held.
    async fn read(&self) -> Result<Option<(Option<String>, Vec<(String, String)>)>, BusError> {
        let (version, names) = fetched::names(&self.store, K::NAME).await?;
        if version.is_some() && version == self.taken {
            return Ok(None);
        }
        let (_, texts) = self.store.sets(K::NAME, &names).await?;
        let texts = names
            .into_iter()
            .zip(texts)
            .filter_map(|(name, text)| text.map(|text| (name, text)))
            .collect();
        Ok(Some((version, texts)))
    }
}

#[async_trait]
impl<K: FetchedKind, S: SeedStore> Take for HeldFetched<K, S> {
    fn kinds(&self) -> &[&'static str] {
        &self.kinds
    }

    async fn take(&mut self) {
        self.take_now().await;
    }
}
