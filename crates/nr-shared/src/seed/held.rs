//! Seed data as a process holds it: each kind in a [`Held`], kept current by a taker the one
//! subscription hands the changes of its kind to ([`super::follow()`]).

use std::marker::PhantomData;
use std::sync::Arc;

use arc_swap::ArcSwap;
use async_trait::async_trait;
use tokio::time::Instant;

use super::fetched::{self, FetchedKind};
use super::follow::load;
use super::{LoadError, SeedKind, SeedStore, Take, take};

/// `K`'s sets as a process holds them: what they compiled to, shared by everything that reads them
/// and replaced whole when new sets are taken.
pub struct Held<K: SeedKind>(Arc<ArcSwap<K::Held>>);

impl<K: SeedKind> Clone for Held<K> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<K: SeedKind> std::fmt::Debug for Held<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("kind", &K::NAME)
            .finish_non_exhaustive()
    }
}

impl<K: SeedKind> Default for Held<K>
where
    K::Held: Default,
{
    fn default() -> Self {
        Self::new(K::Held::default())
    }
}

impl<K: SeedKind> Held<K> {
    /// Holding `held` until it is replaced.
    pub fn new(held: K::Held) -> Self {
        Self(Arc::new(ArcSwap::from_pointee(held)))
    }

    /// `K`'s sets stored now, checked and compiled ([`take`]), with their stamp.
    ///
    /// # Errors
    /// [`LoadError`] when the store cannot be read, holds no set of the kind, or its sets do not
    /// check.
    pub async fn load(store: &impl SeedStore) -> Result<(Self, Option<String>), LoadError> {
        let (held, version) = load::<K>(store).await?;
        tracing::info!(kind = K::NAME, ?version, "seed sets loaded");
        Ok((Self::new(held), version))
    }

    /// `K`'s sets stored now ([`Self::load`]), and the taker that replaces them whenever the kind
    /// changes (one of the process's seed takers, [`super::follow()`]).
    ///
    /// # Errors
    /// [`LoadError`], as [`Self::load`].
    pub async fn hold<S: SeedStore>(store: S) -> Result<(Self, Box<dyn Take>), LoadError> {
        let (held, version) = Self::load(&store).await?;
        let taker = Taker {
            following: Following::new(store, version),
            held: held.clone(),
        };
        Ok((held, Box::new(taker)))
    }

    /// What the sets in use compiled to.
    pub fn now(&self) -> Arc<K::Held> {
        self.0.load_full()
    }

    /// Hold `held` from now on; whoever reads the one before keeps it.
    pub fn replace(&self, held: K::Held) {
        self.0.store(Arc::new(held));
    }
}

/// The taker of one kind's [`Held`]: new sets that check replace those in use.
struct Taker<K: SeedKind, S> {
    following: Following<K, S>,
    held: Held<K>,
}

#[async_trait]
impl<K: SeedKind, S: SeedStore> Take for Taker<K, S> {
    fn takes(&self, kind: &str) -> bool {
        kind == K::NAME
    }

    async fn take(&mut self) {
        if let Some(changed) = self.following.changed().await {
            self.held.replace(self.following.accept(changed));
        }
    }
}

/// One kind's sets as a holder follows them: the stamp of those it took, in use or refused by
/// themselves.
pub struct Following<K: SeedKind, S> {
    store: S,
    taken: Option<String>,
    kind: PhantomData<fn() -> K>,
}

/// `K`'s sets newer than those taken, checked and compiled ([`Following::changed`]), not taken
/// until they are accepted ([`Following::accept`]).
pub struct Changed<K: SeedKind> {
    version: Option<String>,
    held: K::Held,
}

impl<K: SeedKind> std::fmt::Debug for Changed<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Changed")
            .field("kind", &K::NAME)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl<K: SeedKind> Changed<K> {
    /// What they compiled to.
    pub fn held(&self) -> &K::Held {
        &self.held
    }
}

impl<K: SeedKind, S> std::fmt::Debug for Following<K, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Following")
            .field("kind", &K::NAME)
            .field("taken", &self.taken)
            .finish_non_exhaustive()
    }
}

impl<K: SeedKind, S: SeedStore> Following<K, S> {
    /// Following `K`'s sets in `store`, those at `taken` in use.
    pub fn new(store: S, taken: Option<String>) -> Self {
        Self {
            store,
            taken,
            kind: PhantomData,
        }
    }

    /// The stamp of the sets in use, or of those refused by themselves since.
    pub fn taken(&self) -> Option<&str> {
        self.taken.as_deref()
    }

    /// `K`'s sets stored now, when they are not those taken, checked and compiled off the
    /// runtime's threads. Sets that do not check by themselves are refused, said so, and count as
    /// taken: they stay refused until they change again. Sets that check are taken only once
    /// accepted ([`Self::accept`]); until then they are read again at each call.
    pub async fn changed(&mut self) -> Option<Changed<K>> {
        let kind = K::NAME;
        let stored = match self.store.read(kind).await {
            Ok(stored) if stored.version == self.taken => return None,
            Ok(stored) if stored.version.is_none() => {
                tracing::error!(
                    kind,
                    "seed set: none stored (the store lost it); the one in memory stays in use"
                );
                return None;
            }
            Ok(stored) => stored,
            Err(err) => {
                tracing::error!(
                    kind,
                    error = %crate::error::chain(&err),
                    "seed set: the store was not read; the one in memory stays in use"
                );
                return None;
            }
        };
        let version = stored.version.clone();
        let compiled = match tokio::task::spawn_blocking(move || take::<K>(&stored)).await {
            Ok(compiled) => compiled,
            Err(err) => {
                tracing::error!(
                    kind,
                    error = %crate::error::chain(&err),
                    "seed set: its compile did not finish; the one in memory stays in use"
                );
                return None;
            }
        };
        match compiled {
            Ok(held) => Some(Changed { version, held }),
            Err(err) => {
                tracing::error!(
                    kind,
                    error = %err,
                    previous = ?self.taken,
                    "seed set changed but does not check: not taken; the one in memory stays in use"
                );
                self.taken = version;
                None
            }
        }
    }

    /// `changed` is in use from now on: what it compiled to.
    pub fn accept(&mut self, changed: Changed<K>) -> K::Held {
        tracing::info!(kind = K::NAME, version = ?changed.version, "seed set changed");
        self.taken = changed.version;
        changed.held
    }
}

/// The holder of a fetched kind `K`: each text compiled on its own ([`fetched::Compiled`]), those
/// that compile handed to `put` as one.
pub struct HeldFetched<K: FetchedKind, S> {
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
            store,
            taken: None,
            put: Box::new(put),
        };
        holder.take_now().await;
        holder
    }

    /// The kind's texts read and, unless their stamp is held already, compiled and handed over.
    async fn take_now(&mut self) {
        let kind = K::NAME;
        let stored = match self.store.read(kind).await {
            Ok(stored) if stored.version.is_some() && stored.version == self.taken => return,
            Ok(stored) => stored,
            Err(err) => {
                tracing::error!(
                    kind,
                    error = %crate::error::chain(&err),
                    "fetched lists: cannot read them from the store; those in use stay until the next change heard"
                );
                return;
            }
        };
        if stored.sets.is_empty() {
            tracing::error!(
                kind,
                "fetched lists: none in the store: NONE IS IN USE until the worker downloads the lists its configuration names"
            );
        }
        let version = stored.version;
        let texts: Vec<(String, String)> = stored.sets.into_iter().collect();
        let bytes: usize = texts.iter().map(|(_, text)| text.len()).sum();
        let held = texts.len();
        let started = Instant::now();
        let compiled =
            match tokio::task::spawn_blocking(move || fetched::Compiled::<K>::of(&texts)).await {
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
        for refused in &compiled.refused {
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
            lists = compiled.compiled.len(),
            held,
            bytes,
            took_ms = started.elapsed().as_millis() as u64,
            version = ?version,
            "fetched lists compiled"
        );
        (self.put)(compiled.lists);
        self.taken = version;
    }
}

#[async_trait]
impl<K: FetchedKind, S: SeedStore> Take for HeldFetched<K, S> {
    fn takes(&self, kind: &str) -> bool {
        kind == K::NAME
    }

    async fn take(&mut self) {
        self.take_now().await;
    }
}
